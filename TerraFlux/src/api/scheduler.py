"""Automated Background Scheduler for Daily Agronomic Advisory Dispatches."""
import asyncio
import os
import socket
import uuid
from typing import Optional, Callable
from datetime import datetime, timezone, timedelta
from sqlalchemy import update as sa_update
from sqlmodel import Session, select, func
from .database import engine
from ..core.models import FieldModel, SensorModel, AdvisoryAlertModel, SchedulerLockModel
from ..core.models import DispatchLogModel, IrrigationEventModel
from ..core.advisor import (
    AgronomicAdvisor, assess_sensor_data, select_primary_sensor, usable_moisture,
)
from ..core.metrics import inc, gauge, mark_event
from ..core.time_utils import as_utc, hours_between
from ..core.water_balance import WaterBalanceEngine
from ..ingestion.weather import WeatherService
from ..bot.formatter import WhatsAppFormatter
from ..bot.i18n import to_telegram_html
from ..bot.dispatch import AdvisoryDispatcher
from ..actuation import build_plan, execute_plan
from ..bot.twilio_client import TwilioWhatsAppClient
from ..bot.telegram_client import TelegramBotClient
from ..core.logger import logger
from ..core.config import settings

def _mask_contact(value: Optional[str]) -> str:
    """Never write a full phone number or chat id to the application log."""
    if not value:
        return 'none'
    text = str(value)
    if len(text) <= 6:
        return '***'
    return f"{text[:3]}***{text[-2:]}"


DISPATCH_LOCK_NAME = 'daily_advisory_dispatch'
DIGEST_LOCK_NAME = 'weekly_digest'
ESCALATION_LOCK_NAME = 'escalation_check'
DISPATCH_LOCK_TTL_SECONDS = 300
MAINTENANCE_LOCK_TTL_SECONDS = 120


class DailyAdvisoryScheduler:
    """Runs a background loop that evaluates fields and dispatches daily advisories."""

    _task: asyncio.Task = None
    _running: bool = False
    _holder_id: str = f"{socket.gethostname()}:{os.getpid()}:{uuid.uuid4().hex[:8]}"

    @classmethod
    async def start(cls):
        """Start the background scheduler task."""
        if not settings.AUTO_SCHEDULER_ENABLED:
            logger.info("[SCHEDULER] Auto-scheduler is disabled by configuration.")
            return

        cls._running = True
        cls._task = asyncio.create_task(cls._scheduler_loop())
        logger.info("[SCHEDULER] Background Daily Advisory Scheduler started.")

    @classmethod
    async def stop(cls):
        """Stop the background scheduler cleanly."""
        cls._running = False
        if cls._task:
            cls._task.cancel()
            try:
                await cls._task
            except asyncio.CancelledError:
                pass
        logger.info("[SCHEDULER] Background Daily Advisory Scheduler stopped.")

    @classmethod
    async def _scheduler_loop(cls):
        """Loop running every 60 seconds, checking for pending hourly field dispatches in their local timezones."""
        last_checked_hour = -1

        while cls._running:
            try:
                now_utc = datetime.now(timezone.utc)
                current_hour = now_utc.hour

                if current_hour != last_checked_hour:
                    logger.info(f"[SCHEDULER TICK] Checking active fields for hour {current_hour}:00 UTC (timezone-aware)")
                    # The dispatch does blocking DB work and outbound HTTP calls, so it must
                    # not run on the event loop - otherwise every API request waits for it.
                    await asyncio.to_thread(cls.run_hourly_dispatch, target_hour=None)
                    # Digest and escalation are maintenance jobs. They run under their own
                    # leases, so two workers cannot send the same summary twice.
                    await asyncio.to_thread(cls.run_weekly_digest)
                    await asyncio.to_thread(cls.run_escalation_check)
                    last_checked_hour = current_hour

                await asyncio.sleep(60)
            except asyncio.CancelledError:
                break
            except Exception as e:
                logger.exception(f"[SCHEDULER LOOP ERROR] {e}")
                await asyncio.sleep(60)

    @classmethod
    def _acquire_lock(cls, session: Session, name: str, ttl_seconds: int) -> bool:
        """Acquire a cross-process lease with a conditional update.

        Only one API worker may send grower notifications per tick. The update is
        conditional on the lease being expired, so two workers cannot both take an
        expired lease (the previous read-then-write could).
        """
        now = datetime.now(timezone.utc)
        lock = session.exec(
            select(SchedulerLockModel).where(SchedulerLockModel.name == name)
        ).first()

        if lock is None:
            session.add(SchedulerLockModel(
                name=name,
                holder=cls._holder_id,
                acquired_at=now,
                expires_at=now + timedelta(seconds=ttl_seconds)
            ))
            try:
                session.commit()
                return True
            except Exception:
                session.rollback()
                return False

        # ``synchronize_session=False`` matters on SQLite: the ORM would otherwise
        # evaluate the WHERE clause in Python against the loaded row and compare a
        # naive stored timestamp with an aware parameter (TypeError).
        result = session.exec(
            sa_update(SchedulerLockModel)
            .where(
                SchedulerLockModel.name == name,
                SchedulerLockModel.expires_at <= now,
            )
            .values(
                holder=cls._holder_id,
                acquired_at=now,
                expires_at=now + timedelta(seconds=ttl_seconds),
            )
            .execution_options(synchronize_session=False)
        )
        session.commit()
        return bool(getattr(result, 'rowcount', 0) == 1)

    @classmethod
    def _release_lock(cls, session: Session, name: str = DISPATCH_LOCK_NAME) -> None:
        """Release the lease so the next worker can run."""
        lock = session.exec(
            select(SchedulerLockModel).where(SchedulerLockModel.name == name)
        ).first()
        if lock and lock.holder == cls._holder_id:
            lock.expires_at = datetime.now(timezone.utc)
            session.add(lock)
            try:
                session.commit()
            except Exception:
                session.rollback()

    @classmethod
    def _acquire_dispatch_lock(cls, session: Session, ttl_seconds: int = DISPATCH_LOCK_TTL_SECONDS) -> bool:
        return cls._acquire_lock(session, DISPATCH_LOCK_NAME, ttl_seconds)

    @classmethod
    def _release_dispatch_lock(cls, session: Session) -> None:
        cls._release_lock(session, DISPATCH_LOCK_NAME)

    @classmethod
    def _under_lock(cls, name: str, ttl: int, operation: Callable[[], int]) -> int:
        """Run a maintenance operation only when this worker wins the lease."""
        with Session(engine) as session:
            if not cls._acquire_lock(session, name, ttl):
                logger.info(f"[SCHEDULER SKIPPED] Another worker holds the '{name}' lease")
                return 0
            try:
                return operation()
            finally:
                cls._release_lock(session, name)

    @classmethod
    def run_hourly_dispatch(cls, target_hour: Optional[int] = None, force: bool = False) -> int:
        """Evaluate and dispatch alerts for all active fields in their local farm timezones.

        If target_hour is provided (e.g. testing), evaluates fields configured for that hour.
        If target_hour is None (live background scheduler), evaluates each field against its local wall-clock hour.
        """
        dispatched_count = 0
        twilio = TwilioWhatsAppClient()
        telegram = TelegramBotClient()

        now_utc = datetime.now(timezone.utc)

        with Session(engine) as session:
            # Leader election: only one worker may dispatch per tick.
            if not force:
                if not cls._acquire_dispatch_lock(session):
                    logger.info("[SCHEDULER SKIPPED] Another worker holds the dispatch lease")
                    return 0
            try:
                dispatched_count = cls._dispatch_fields(
                    session=session,
                    target_hour=target_hour,
                    force=force,
                    now_utc=now_utc,
                    twilio=twilio,
                    telegram=telegram
                )
            finally:
                if not force:
                    cls._release_dispatch_lock(session)

        return dispatched_count

    @classmethod
    def _in_quiet_hours(cls, field: FieldModel, local_now) -> bool:
        """True when the local time is inside the configured quiet hours."""
        start = getattr(field, 'quiet_hours_start', None)
        end = getattr(field, 'quiet_hours_end', None)
        if not start or not end:
            return False
        try:
            start_h, start_m = [int(part) for part in str(start).split(':')[:2]]
            end_h, end_m = [int(part) for part in str(end).split(':')[:2]]
        except (TypeError, ValueError):
            return False
        current = local_now.hour * 60 + local_now.minute
        start_minutes = start_h * 60 + start_m
        end_minutes = end_h * 60 + end_m
        if start_minutes <= end_minutes:
            return start_minutes <= current < end_minutes
        # The window crosses midnight (e.g. 22:00 -> 06:00)
        return current >= start_minutes or current < end_minutes

    @classmethod
    def run_weekly_digest(cls) -> int:
        """Send the weekly summary to every block that enabled the digest."""
        return cls._under_lock(DIGEST_LOCK_NAME, MAINTENANCE_LOCK_TTL_SECONDS, cls._send_weekly_digests)

    @classmethod
    def _send_weekly_digests(cls) -> int:
        from zoneinfo import ZoneInfo

        sent_count = 0
        twilio = TwilioWhatsAppClient()
        telegram = TelegramBotClient()

        with Session(engine) as session:
            fields = session.exec(
                select(FieldModel).where(FieldModel.active).where(FieldModel.digest_enabled)
            ).all()

            for field in fields:
                try:
                    try:
                        tz = ZoneInfo(field.timezone or 'Europe/Berlin')
                    except Exception:
                        tz = ZoneInfo('Europe/Berlin')
                    local_now = datetime.now(tz)
                    digest_hour = field.digest_hour if field.digest_hour is not None else 8
                    if local_now.weekday() != int(field.digest_day or 0) or local_now.hour != int(digest_hour):
                        continue

                    today_start = local_now.replace(hour=0, minute=0, second=0, microsecond=0)
                    cutoff_utc = as_utc(today_start).replace(tzinfo=None)
                    already_sent = session.exec(
                        select(DispatchLogModel)
                        .where(DispatchLogModel.field_id == field.id)
                        .where(DispatchLogModel.channel == 'digest')
                        .where(DispatchLogModel.created_at >= cutoff_utc)
                        # A failed attempt must be retried; a simulated one has no
                        # configured channel to retry and would just spam the log.
                        .where(DispatchLogModel.status.in_(('sent', 'simulated')))
                    ).first()
                    if already_sent:
                        continue

                    summary = cls._build_digest_summary(session, field)
                    message = WhatsAppFormatter.format_digest(field, summary)

                    outcomes = []
                    if field.farmer_chat_id:
                        outcomes.append(('telegram', telegram.send_message(
                            field.farmer_chat_id, to_telegram_html(message)
                        )))
                    if field.farmer_phone:
                        outcomes.append(('whatsapp', twilio.send_message(field.farmer_phone, message)))

                    delivered = any(o.get('status') == 'sent' for _, o in outcomes)
                    simulated = any(o.get('status') == 'simulated' for _, o in outcomes)
                    status = 'sent' if delivered else ('simulated' if simulated else 'failed')
                    detail = f'weekly digest {today_start.date()} | ' + ', '.join(
                        f"{channel}:{outcome.get('status', 'unknown')}" for channel, outcome in outcomes
                    )

                    session.add(DispatchLogModel(
                        field_id=field.id, channel='digest', target=field.farmer_phone or '',
                        status=status, attempts=1, detail=detail[:500]
                    ))
                    session.commit()
                    if delivered:
                        sent_count += 1
                        logger.info(f"[DIGEST] Weekly summary sent for '{field.name}'")
                    else:
                        logger.error(f"[DIGEST NOT DELIVERED] '{field.name}': {detail}")
                except Exception as e:
                    logger.exception(f"[DIGEST FAILED] Field: {field.name} | Error: {e}")
                    session.rollback()

        return sent_count

    @classmethod
    def _build_digest_summary(cls, session: Session, field: FieldModel) -> dict:
        """Collect the numbers of the last seven days."""
        since = datetime.now(timezone.utc) - timedelta(days=7)
        events = session.exec(
            select(IrrigationEventModel)
            .where(IrrigationEventModel.field_id == field.id)
            .where(IrrigationEventModel.timestamp >= since)
        ).all()
        alerts = session.exec(
            select(AdvisoryAlertModel)
            .where(AdvisoryAlertModel.field_id == field.id)
            .where(AdvisoryAlertModel.timestamp >= since)
        ).all()
        sensors = session.exec(select(SensorModel).where(SensorModel.field_id == field.id)).all()
        sensor = select_primary_sensor(sensors)
        # No reading is not 0 %, and a stale reading is not "now". The digest says
        # "n/a" rather than presenting old data as the current soil state.
        moisture = usable_moisture(sensor)
        status = WaterBalanceEngine.analyze_soil_status(
            current_moisture_pct=moisture,
            crop_key=field.crop_key,
            growth_stage=field.growth_stage,
            soil_key=field.soil_key
        )
        return {
            'moisture_pct': moisture,
            'threshold_pct': status.threshold_moisture_pct,
            'applied_net_depth_mm': round(sum(e.depth_applied_mm for e in events), 1),
            'irrigations': len(events),
            # These two are sums of forecast values attached to advisories, not measured
            # weather totals. The message labels them as forecast sums.
            'et0_mm': round(sum(a.forecast_et0_mm for a in alerts), 1),
            'rain_mm': round(sum(a.forecast_rain_mm for a in alerts), 1)
        }

    @classmethod
    def run_escalation_check(cls) -> int:
        """Notify the escalation contact about critical advisories that stay unconfirmed."""
        return cls._under_lock(ESCALATION_LOCK_NAME, MAINTENANCE_LOCK_TTL_SECONDS, cls._escalate)

    @classmethod
    def _escalate(cls) -> int:
        escalated_count = 0
        twilio = TwilioWhatsAppClient()

        with Session(engine) as session:
            fields = session.exec(
                select(FieldModel)
                .where(FieldModel.active)
                .where(
                    (FieldModel.escalation_phone.is_not(None))
                    | (FieldModel.farmer_chat_id.is_not(None))
                )
            ).all()

            now = datetime.now(timezone.utc)
            for field in fields:
                try:
                    age_limit = now - timedelta(hours=settings.ESCALATION_AFTER_HOURS)
                    alerts = session.exec(
                        select(AdvisoryAlertModel)
                        .where(AdvisoryAlertModel.field_id == field.id)
                        .where(AdvisoryAlertModel.status == 'PENDING')
                        .where(AdvisoryAlertModel.urgency == 'CRITICAL')
                        .where(AdvisoryAlertModel.timestamp <= age_limit)
                        .order_by(AdvisoryAlertModel.timestamp.desc())
                    ).all()

                    for alert in alerts:
                        already = session.exec(
                            select(DispatchLogModel)
                            .where(DispatchLogModel.alert_id == alert.id)
                            .where(DispatchLogModel.channel == 'escalation')
                            # Only a real delivery closes the escalation. A prior
                            # failed attempt must be retried on the next tick.
                            .where(DispatchLogModel.status == 'sent')
                        ).first()
                        if already:
                            continue

                        sensors = session.exec(
                            select(SensorModel).where(SensorModel.field_id == field.id)
                        ).all()
                        sensor = select_primary_sensor(sensors)
                        moisture = usable_moisture(sensor)
                        status = WaterBalanceEngine.analyze_soil_status(
                            current_moisture_pct=moisture,
                            crop_key=field.crop_key,
                            growth_stage=field.growth_stage,
                            soil_key=field.soil_key
                        )
                        age_hours = int(hours_between(now, alert.timestamp))
                        summary = {
                            'age_hours': age_hours,
                            'reason': 'critical moisture deficit, recommendation not confirmed',
                            'moisture_pct': moisture,
                            'threshold_pct': status.threshold_moisture_pct,
                            'action': f'Water {alert.recommended_gross_mm:.1f} mm at {alert.recommended_start_time}'
                        }
                        message = WhatsAppFormatter.format_escalation(field, summary)
                        # Telegram-first deployments have no second phone identity. Prefer
                        # the block's own Telegram chat when Twilio is not configured, so
                        # escalation is not silently Twilio-only. The phone (when present)
                        # stays the second-contact channel.
                        if field.escalation_phone and settings.TWILIO_ACCOUNT_SID and settings.TWILIO_AUTH_TOKEN:
                            outcome = twilio.send_message(field.escalation_phone, message)
                            target = field.escalation_phone
                            via = 'whatsapp'
                        elif field.farmer_chat_id:
                            outcome = TelegramBotClient().send_message(
                                field.farmer_chat_id, to_telegram_html(message)
                            )
                            target = field.farmer_chat_id
                            via = 'telegram'
                        elif field.escalation_phone:
                            outcome = twilio.send_message(field.escalation_phone, message)
                            target = field.escalation_phone
                            via = 'whatsapp'
                        else:
                            continue

                        delivered = outcome.get('status') == 'sent'
                        target_label = target[:11] + '***' + target[-3:] if len(target) > 15 else '***'
                        session.add(DispatchLogModel(
                            field_id=field.id, alert_id=alert.id, channel='escalation',
                            target=target, status=outcome.get('status', 'failed'),
                            attempts=1,
                            detail=(f'escalated via {via} after {age_hours} h' if delivered
                                    else f'escalation via {via} not delivered: {outcome.get("status")}')
                        ))
                        if delivered:
                            # Only a real delivery closes the escalation. A simulated or
                            # failed send must stay pending so the next tick retries.
                            alert.status = 'ESCALATED'
                            session.add(alert)
                            escalated_count += 1
                            logger.info(
                                f"[ESCALATION] Field '{field.name}' escalated via {via} to "
                                f"{target_label} after {age_hours} h"
                            )
                        else:
                            logger.error(
                                f"[ESCALATION NOT DELIVERED] Field '{field.name}' "
                                f"({outcome.get('status')}); alert stays pending"
                            )
                        session.commit()
                except Exception as e:
                    logger.exception(f"[ESCALATION FAILED] Field: {field.name} | Error: {e}")
                    session.rollback()

        return escalated_count

    @classmethod
    def _recent_data_notice(cls, session: Session, field: FieldModel) -> bool:
        """True when the grower already received a no-data notice today."""
        cutoff = datetime.now(timezone.utc) - timedelta(hours=20)
        return session.exec(
            select(DispatchLogModel)
            .where(DispatchLogModel.field_id == field.id)
            .where(DispatchLogModel.channel == 'data_quality')
            .where(DispatchLogModel.created_at >= cutoff)
        ).first() is not None

    @classmethod
    def _notify_data_issue(cls, session: Session, field: FieldModel, decision, weather,
                           telegram: TelegramBotClient, twilio: TwilioWhatsAppClient) -> None:
        """Tell the grower that the block cannot be advised, once per day."""
        if cls._recent_data_notice(session, field):
            return
        message = WhatsAppFormatter.format_daily_advisory(field, decision, weather)
        outcomes = []
        if field.farmer_chat_id:
            outcomes.append(('telegram', telegram.send_message(
                field.farmer_chat_id, to_telegram_html(message)
            )))
        if field.farmer_phone:
            outcomes.append(('whatsapp', twilio.send_message(field.farmer_phone, message)))
        delivered = any(o.get('status') == 'sent' for _, o in outcomes)
        simulated = any(o.get('status') == 'simulated' for _, o in outcomes)
        status = 'sent' if delivered else ('simulated' if simulated else 'failed')
        session.add(DispatchLogModel(
            field_id=field.id, channel='data_quality', target=field.farmer_phone or '',
            status=status, attempts=1,
            detail=(f'no irrigation advice: {decision.data_quality} - {decision.reason}')[:500]
        ))
        session.commit()
        inc('terraflux_advisory_no_data_total', {'quality': decision.data_quality})
        logger.warning(
            f"[NO DATA] Field '{field.name}': {decision.data_quality} - no advisory issued "
            f"({decision.reason})"
        )

    @classmethod
    def _dispatch_fields(
        cls,
        session: Session,
        target_hour: Optional[int],
        force: bool,
        now_utc: datetime,
        twilio: TwilioWhatsAppClient,
        telegram: TelegramBotClient
    ) -> int:
        """Evaluate every eligible field and dispatch its advisory. Returns the count."""
        from zoneinfo import ZoneInfo

        dispatched_count = 0
        statement = select(FieldModel).where(FieldModel.active)
        if target_hour is not None:
            statement = statement.where(FieldModel.daily_alert_hour == target_hour)
        fields = session.exec(statement).all()

        for field in fields:
            try:
                # When running in live background mode (target_hour is None), check field's local wall-clock hour
                if target_hour is None:
                    try:
                        tz = ZoneInfo(field.timezone or 'Europe/Berlin')
                        local_now = datetime.now(tz)
                    except Exception:
                        local_now = now_utc
                    if local_now.hour != field.daily_alert_hour:
                        continue
                    if cls._in_quiet_hours(field, local_now):
                        logger.info(f"[SCHEDULER SKIPPED] Field '{field.name}' is in quiet hours")
                        continue
                # Skip if paused
                if not force and field.paused_until and as_utc(field.paused_until) > now_utc:
                    logger.info(f"[SCHEDULER SKIPPED] Field: {field.name} is paused until {field.paused_until}")
                    continue

                # Idempotency guard: prevent duplicate dispatch if already evaluated within the past 20 hours
                if not force:
                    cutoff_time = now_utc - timedelta(hours=20)
                    existing_recent_alert = session.exec(
                        select(AdvisoryAlertModel)
                        .where(AdvisoryAlertModel.field_id == field.id)
                        .where(AdvisoryAlertModel.timestamp >= cutoff_time)
                    ).first()
                    if existing_recent_alert:
                        logger.info(f"[SCHEDULER IDEMPOTENT SKIP] Field: {field.name} already dispatched recently")
                        continue

                sensors = session.exec(select(SensorModel).where(SensorModel.field_id == field.id)).all()
                sensor = sensors[0] if sensors else None
                zone = None
                valve_id = None
                current_moisture = sensor.last_moisture_pct if sensor else None
                stale_hours = None

                # Zone level advisory: the driest zone that has data decides.
                critical = AgronomicAdvisor.select_critical_zone(field, sensors)
                if critical:
                    sensor, zone, valve_id, current_moisture, stale_hours = critical

                data = assess_sensor_data(sensor)
                weather = WeatherService.get_forecast(field.latitude, field.longitude)
                decision = AgronomicAdvisor.evaluate_field(
                    field, current_moisture, weather,
                    hours_since_reading=stale_hours if stale_hours is not None else data.age_hours,
                    zone=zone,
                    valve_id=valve_id,
                    data_quality=data.quality,
                    data_source=data.source
                )

                # No measurement, or a stale one: never fabricate a recommendation.
                if decision.data_quality in ('no_data', 'stale'):
                    cls._notify_data_issue(session, field, decision, weather, telegram, twilio)
                    continue

                message_text = WhatsAppFormatter.format_daily_advisory(field, decision, weather)

                alert = AdvisoryAlertModel(
                    field_id=field.id,
                    timestamp=datetime.now(timezone.utc),
                    soil_moisture_pct=current_moisture,
                    threshold_pct=decision.soil_status.threshold_moisture_pct,
                    forecast_et0_mm=weather.et0_tomorrow_mm,
                    forecast_rain_mm=weather.rain_next_48h_mm,
                    recommended_depth_mm=decision.target_depth_mm,
                    recommended_gross_mm=decision.gross_depth_mm,
                    recommended_duration_min=decision.duration_minutes,
                    recommended_start_time=decision.optimal_start_time,
                    zone=decision.zone,
                    urgency=decision.urgency,
                    status='PENDING' if decision.should_irrigate else 'AUTO_LOGGED',
                    message_text=message_text
                )
                session.add(alert)
                session.commit()
                session.refresh(alert)
                inc('terraflux_advisory_total', {'urgency': decision.urgency})
                mark_event('last_advisory_at')

                # Deliver through every configured channel; every attempt is persisted
                # and transient failures are retried.
                dispatch_result = AdvisoryDispatcher.dispatch(
                    session=session, field=field, alert=alert, decision=decision, weather=weather
                )

                # Optional valve actuation (off by default - the controller is simulated
                # unless VALVE_CONTROLLER_URL is configured).
                if settings.AUTO_ACTUATION_ENABLED:
                    plan = build_plan(field, decision)
                    if plan:
                        execute_plan(session, plan, alert)
                    else:
                        logger.info(f"[SCHEDULER] No valve plan for '{field.name}' - nothing to actuate")

                dispatched_count += 1
                level = logger.info if dispatch_result.delivered else logger.error
                level(
                    f"[SCHEDULED DISPATCH] Field: {field.name} -> "
                    f"Phone: {_mask_contact(field.farmer_phone)} | "
                    f"Chat: {_mask_contact(field.farmer_chat_id)} | "
                    f"delivered: {dispatch_result.delivered} | "
                    f"sent: {dispatch_result.sent} | simulated: {dispatch_result.simulated} | "
                    f"attempts: {dispatch_result.attempts} | failures: {dispatch_result.failures}"
                )
            except Exception as e:
                logger.exception(f"[SCHEDULED DISPATCH FAILED] Field: {field.name} | Error: {e}")

        # Publish freshness gauges for /healthz.
        try:
            cutoff = datetime.now(timezone.utc) - timedelta(hours=settings.MAX_READING_AGE_HOURS)
            reading_at = func.coalesce(SensorModel.last_measurement_at, SensorModel.last_seen)
            stale = session.exec(
                select(SensorModel)
                .where(SensorModel.last_moisture_pct.is_not(None))
                .where(reading_at.is_(None) | (reading_at < cutoff))
            ).all()
            gauge('terraflux_stale_probes', len(stale))
        except Exception:
            pass

        return dispatched_count
