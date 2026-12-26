"""Two-Way WhatsApp Webhook Command Handler & Dispatcher."""
import re
from datetime import datetime, timezone, timedelta
from typing import Dict, Any, Tuple, Optional
from sqlalchemy.exc import IntegrityError
from sqlmodel import Session, select

from ..core.models import (
    FieldModel,
    SensorModel,
    IrrigationEventModel,
    AdvisoryAlertModel,
    AuditLogModel,
    ProcessedUpdateModel,
)
from ..core.advisor import select_primary_sensor, usable_moisture
from ..core.time_utils import as_utc, hours_between
from ..core.water_balance import WaterBalanceEngine
from ..core.logger import logger
from .formatter import WhatsAppFormatter
from .i18n import normalize_language, to_telegram_html, translate

# A confirmation that repeats within this window is answered instead of logged, so a
# double-tapped Telegram button cannot book the same watering twice.
IRRIGATION_DEDUP_WINDOW_HOURS = 12.0


def _phone_variants(value: str) -> set:
    """Compare phone numbers across Meta (digits) and stored E.164 (+49...) formats."""
    text = str(value or '').strip()
    digits = re.sub(r'\D', '', text)
    return {candidate for candidate in (text, digits, f'+{digits}', f'00{digits}') if candidate}


def _mask(value: Optional[str]) -> str:
    """Mask a bearer credential for logs and audit detail."""
    if not value:
        return 'none'
    text = str(value)
    return '***' + text[-4:] if len(text) > 4 else '***'


def _describe_soil_status(field: FieldModel, sensor: Optional[SensorModel]) -> str:
    """Human readable soil status based on the FAO-56 threshold for this field."""
    lang = normalize_language(getattr(field, 'language', 'en') or 'en')
    moisture = usable_moisture(sensor)
    if moisture is None:
        return translate('state.no_data', lang)
    status = WaterBalanceEngine.analyze_soil_status(
        current_moisture_pct=moisture,
        crop_key=field.crop_key,
        growth_stage=field.growth_stage,
        soil_key=field.soil_key
    )
    threshold = f"{status.threshold_moisture_pct:.1f}"
    if status.is_stressed:
        return translate('state.stressed', lang, threshold=threshold)
    if moisture <= status.threshold_moisture_pct + 1.5:
        return translate('state.approaching', lang, threshold=threshold)
    return translate('state.optimal', lang, threshold=threshold)


def _parse_action(raw: str) -> Tuple[str, Optional[int], Optional[str]]:
    """Split an inbound command into action, optional field id and optional zone.

    Telegram inline buttons carry the scope of the advice:
    ``ACTION|field_id|zone`` (e.g. ``DONE|3|A1``). Plain text commands such as
    ``DONE`` or ``WATER 15MM`` have no scope.
    """
    parts = raw.strip().split('|')
    action = parts[0].strip().upper()
    field_id = None
    zone = None
    if len(parts) > 1 and parts[1].strip().isdigit():
        field_id = int(parts[1].strip())
    if len(parts) > 2 and parts[2].strip():
        zone = parts[2].strip().upper()
    return action, field_id, zone


def _recent_duplicate_confirmation(
    session: Session,
    field_id: int,
    zone: Optional[str] = None
) -> Optional[Tuple[float, str, Optional[str]]]:
    """Find a confirmation that a new DONE within the dedup window would duplicate.

    Returns ``(depth_mm, when_utc, zone)`` of the already recorded watering, or
    ``None`` when the block was not confirmed recently. Two anchors count as a
    duplicate: an advisory that was already accepted (or auto-logged), and a
    confirmation event written by the chat handler.
    """
    now = datetime.now(timezone.utc)

    alert_stmt = select(AdvisoryAlertModel).where(AdvisoryAlertModel.field_id == field_id)
    if zone:
        alert_stmt = alert_stmt.where(AdvisoryAlertModel.zone == zone)
    latest_alert = session.exec(
        alert_stmt.order_by(AdvisoryAlertModel.timestamp.desc())
    ).first()
    if (
        latest_alert is not None
        and latest_alert.status in ('ACCEPTED', 'AUTO_LOGGED')
        and latest_alert.recommended_depth_mm > 0
        and hours_between(now, latest_alert.timestamp) <= IRRIGATION_DEDUP_WINDOW_HOURS
    ):
        return (
            latest_alert.recommended_depth_mm,
            as_utc(latest_alert.timestamp).strftime('%Y-%m-%d %H:%M'),
            latest_alert.zone
        )

    event_stmt = select(IrrigationEventModel).where(
        IrrigationEventModel.field_id == field_id,
        IrrigationEventModel.source.in_(('whatsapp_reply', 'whatsapp_custom_command'))
    )
    if zone:
        event_stmt = event_stmt.where(IrrigationEventModel.zone == zone)
    latest_event = session.exec(
        event_stmt.order_by(IrrigationEventModel.timestamp.desc())
    ).first()
    if latest_event is not None and hours_between(now, latest_event.timestamp) <= IRRIGATION_DEDUP_WINDOW_HOURS:
        return (
            latest_event.depth_applied_mm,
            as_utc(latest_event.timestamp).strftime('%Y-%m-%d %H:%M'),
            latest_event.zone
        )
    return None


def _claim_telegram_update(session: Session, update: Dict[str, Any]) -> bool:
    """Record an inbound update id; False when it was already processed.

    Telegram retries a webhook it considers failed, so idempotency is required for
    commands that write (DONE, WATER, DELAY).
    """
    key = update.get('update_id')
    if key is None and isinstance(update.get('callback_query'), dict):
        key = update['callback_query'].get('id')
    if key is None:
        return True
    key_text = str(key)
    existing = session.exec(
        select(ProcessedUpdateModel).where(
            ProcessedUpdateModel.channel == 'telegram',
            ProcessedUpdateModel.update_key == key_text,
        )
    ).first()
    if existing:
        return False
    session.add(ProcessedUpdateModel(channel='telegram', update_key=key_text))
    try:
        session.commit()
        return True
    except IntegrityError:
        session.rollback()
        return False


class WhatsAppCommandHandler:
    """Parses incoming WhatsApp replies from growers and executes actions."""

    @classmethod
    def _start_onboarding(
        cls,
        session: Session,
        from_number: str,
        token: str,
        confirm_rebind: bool = False
    ) -> str:
        """Bind a Telegram chat to a block through a single-use invite token.

        A token that is already linked to a different chat requires an explicit
        ``confirm`` suffix; the previous device is notified. The token is cleared
        afterwards, so a leaked onboarding link is worthless after use.
        """
        target_field = session.exec(select(FieldModel).where(FieldModel.invite_token == token)).first()
        if not target_field:
            return (
                "⚠️ *Invalid or expired invite code.*\n"
                "Ask your administrator for a fresh invite link from the TerraFlux dashboard."
            )
        if not target_field.invite_token_is_valid():
            return (
                "⚠️ *This invite link has expired or was already used.*\n"
                "Ask your administrator to generate a new one in the TerraFlux dashboard."
            )

        previous_chat = target_field.farmer_chat_id
        replacing = bool(previous_chat and str(previous_chat) != str(from_number))
        if replacing and not confirm_rebind:
            return (
                f"🔐 *This invite is already linked to another device for {target_field.name}.*\n\n"
                f"If you want to move the advisory channel to this Telegram account, reply:\n"
                f"`/start {token} confirm`\n\n"
                "The previous device will be notified and will stop receiving advisories."
            )

        if replacing:
            # Best effort: tell the old device before it silently stops receiving advice.
            try:
                from .telegram_client import TelegramBotClient
                TelegramBotClient().send_message(
                    previous_chat,
                    to_telegram_html(
                        f"⚠️ *TerraFlux advisory channel moved*\n"
                        f"'{target_field.name}' is now linked to another Telegram account. "
                        f"This device will no longer receive its advisories."
                    )
                )
            except Exception as exc:
                logger.warning(f"[ONBOARDING] Could not notify the previous chat: {exc}")

        target_field.farmer_chat_id = str(from_number)
        target_field.invite_token_used_at = datetime.now(timezone.utc)
        target_field.invite_token = None
        target_field.invite_token_expires_at = None
        session.add(target_field)
        session.add(AuditLogModel(
            action='invite_token_rebind' if replacing else 'invite_token_bind',
            actor=str(from_number),
            field_id=target_field.id,
            detail=(f"token {_mask(token)}; replaced {_mask(previous_chat)}" if replacing
                    else f"token {_mask(token)}")
        ))
        session.commit()
        session.refresh(target_field)
        logger.info(
            f"[TELEGRAM ONBOARDING] chat {_mask(from_number)} linked to field "
            f"'{target_field.name}' (id={target_field.id}); token {_mask(token)} consumed"
        )
        return (
            f"🎉 *Welcome to TerraFlux!*\n\n"
            f"Your Telegram account has been linked to *{target_field.name}* ({target_field.location_name}).\n\n"
            f"🌿 *Crop:* {target_field.crop_key.capitalize()} ({target_field.growth_stage})\n"
            f"📍 *Area:* {target_field.area_ha} ha\n"
            f"💧 *Target Emitters:* {target_field.drip_emitter_lph} L/h @ {target_field.drip_emitter_spacing_m}m\n\n"
            f"You will automatically receive daily irrigation advisories here.\n"
            f"Type *STATUS* to check live soil moisture, or *HELP* for command options."
        )

    @classmethod
    def handle_incoming_message(
        cls,
        session: Session,
        from_number: str,
        message_body: str,
        preset_field: Optional[FieldModel] = None,
    ) -> str:
        """Processes inbound message and returns text reply.

        ``preset_field`` is used by the authenticated dashboard simulator: the block
        comes from the selected field rather than from a phone number/chat id lookup,
        so a new block with no chat id is still usable and can never act on another
        tenant's block.
        """
        clean_text = message_body.strip().upper()
        action, payload_field_id, payload_zone = _parse_action(message_body)

        # Check for Telegram /start onboarding and deep-link token
        if clean_text.startswith("/START") or clean_text.startswith("START"):
            start_parts = message_body.strip().split()
            token = start_parts[1].strip() if len(start_parts) > 1 else None
            confirm_rebind = len(start_parts) > 2 and start_parts[2].strip().lower() == 'confirm'

            if token:
                return cls._start_onboarding(session, from_number, token, confirm_rebind)

            # /start without token: check if already linked
            existing = session.exec(
                select(FieldModel).where(
                    (FieldModel.farmer_chat_id == str(from_number))
                    | (FieldModel.farmer_phone.in_(_phone_variants(from_number)))
                )
            ).first()
            if existing:
                return (
                    f"👋 *Welcome back, {existing.farmer_name}!* You are connected to *{existing.name}*.\n\n"
                    f"Type *STATUS* for current sensor readings, *DONE* to confirm irrigation, or *HELP* for command options."
                )
            return (
                "🌱 *Welcome to TerraFlux (FieldSense Engine)!*\n\n"
                "To link your Telegram account to your farm, please open the private invite link from your dashboard or send:\n"
                "`/start <your_invite_token>`"
            )

        if preset_field is not None:
            # Authenticated simulator: the caller already proved ownership of this block.
            matching_fields = [preset_field]
        else:
            # Look up all fields matching this farmer's phone number or Telegram chat_id
            statement = select(FieldModel).where(
                (FieldModel.farmer_phone.in_(_phone_variants(from_number)))
                | (FieldModel.farmer_chat_id == str(from_number))
            )
            matching_fields = session.exec(statement).all()

        if not matching_fields:
            logger.warning(f"[SECURITY] Message from unregistered number / user: {_mask(from_number)}")
            return (
                f"⚠️ *Unregistered Number:* The phone number / chat ID {from_number} is not associated with any active TerraFlux farm.\n"
                "Please contact your agricultural manager or register this phone in your account."
            )

        # Select target field: an inline button names the block explicitly, otherwise
        # fall back to the block with the most recent pending alert.
        field = matching_fields[0]
        if payload_field_id is not None:
            scoped = next((f for f in matching_fields if f.id == payload_field_id), None)
            if scoped is None:
                logger.warning(
                    f"[SECURITY] Sender {_mask(from_number)} tried to act on field {payload_field_id} "
                    f"which does not belong to them"
                )
                return (
                    "⚠️ *Unknown Block:* This action refers to a farm block that is not linked "
                    "to your account. Please contact your agricultural manager."
                )
            field = scoped
        else:
            for f in matching_fields:
                first_word = f.name.split()[0].upper()
                if first_word in clean_text:
                    field = f
                    break
            else:
                field_ids = [f.id for f in matching_fields]
                pending_alert = session.exec(
                    select(AdvisoryAlertModel)
                    .where(AdvisoryAlertModel.field_id.in_(field_ids))
                    .where(AdvisoryAlertModel.status == 'PENDING')
                    .order_by(AdvisoryAlertModel.timestamp.desc())
                ).first()
                if pending_alert:
                    field = next((f for f in matching_fields if f.id == pending_alert.field_id), matching_fields[0])

        # Zone aware probe selection: an inline button may name the zone.
        zone_sensors = session.exec(
            select(SensorModel).where(SensorModel.field_id == field.id)
        ).all()
        sensor = None
        if payload_zone:
            sensor = next((s for s in zone_sensors if (s.zone or '').upper() == payload_zone), None)
        if sensor is None and zone_sensors:
            sensor = select_primary_sensor(zone_sensors)

        # 1. Handle HELP
        if "HELP" in action or "INFO" in action:
            return WhatsAppFormatter.format_help(normalize_language(getattr(field, 'language', 'en')))

        # 2. Handle STATUS
        if "STATUS" in action or "CHECK" in action:
            if len(matching_fields) > 1 and "ALL" in action:
                lines = [f"📊 *TerraFlux Status Summary ({len(matching_fields)} Fields)*"]
                for f in matching_fields:
                    s = select_primary_sensor(
                        session.exec(select(SensorModel).where(SensorModel.field_id == f.id)).all()
                    )
                    reading = usable_moisture(s)
                    moisture = f"{reading:.1f}%" if reading is not None else "no data"
                    lines.append(f"• *{f.name}:* {moisture} VWC")
                return "\n".join(lines)

            status_text = _describe_soil_status(field, sensor)
            return WhatsAppFormatter.format_status_reply(field, sensor, status_text)

        # Helper to compute physical VWC increase from a NET depth that reached the root zone.
        # The efficiency factor is NOT applied here: the depth is already the net water
        # that infiltrated, so only the root-zone conversion applies.
        def calculate_added_vwc(net_depth_mm: float) -> float:
            crop_params = WaterBalanceEngine.get_crop_params(field.crop_key)
            zr = float(crop_params.get("root_depth_m", 1.0))
            return net_depth_mm * (100.0 / (1000.0 * max(0.2, zr)))

        # 3. Handle DONE / YES / OK
        # A daily advisory is confirmed at most once: only a PENDING recommendation
        # can be consumed, and a repeat inside the dedup window is answered instead
        # of logged, so a double-tapped button cannot book the same watering twice.
        # Additional waterings use the explicit WATER command.
        if action in ("DONE", "YES", "OK", "IRRIGATED", "FINISHED", "FERTIG"):
            lang = normalize_language(getattr(field, 'language', 'en'))
            alert_stmt = (
                select(AdvisoryAlertModel)
                .where(AdvisoryAlertModel.field_id == field.id)
                .where(AdvisoryAlertModel.status == 'PENDING')
                .where(AdvisoryAlertModel.recommended_depth_mm > 0)
            )
            if payload_zone:
                alert_stmt = alert_stmt.where(AdvisoryAlertModel.zone == payload_zone)
            alert = session.exec(
                alert_stmt.order_by(AdvisoryAlertModel.timestamp.desc())
            ).first()

            if alert is not None:
                net_depth = alert.recommended_depth_mm
                duration = alert.recommended_duration_min
                event_zone = payload_zone or alert.zone
                gross_depth = (alert.recommended_gross_mm
                               if alert.recommended_gross_mm and alert.recommended_gross_mm > 0
                               else WaterBalanceEngine.calculate_gross_depth_mm(net_depth, field.irrigation_efficiency))
                basis = 'confirmed against advisory'
            else:
                duplicate = _recent_duplicate_confirmation(session, field.id, payload_zone)
                if duplicate is not None:
                    prev_depth, prev_time, prev_zone = duplicate
                    logger.info(
                        f"[DUPLICATE CONFIRMATION] Field: {field.name} | "
                        f"previous {prev_depth}mm at {prev_time} UTC - no new event logged"
                    )
                    return WhatsAppFormatter.format_duplicate_reply(
                        field.name, prev_depth, prev_time, zone=prev_zone, language=lang
                    )
                # A confirmation without a pending irrigation advisory (for example
                # the grower watered by hand) falls back to a documented default
                # depth instead of logging a meaningless 0 mm event.
                net_depth = 10.0
                duration = WaterBalanceEngine.calculate_irrigation_duration_min(
                    net_depth, field.application_rate_mm_h
                )
                event_zone = payload_zone
                gross_depth = WaterBalanceEngine.calculate_gross_depth_mm(
                    net_depth_mm=net_depth,
                    irrigation_efficiency=field.irrigation_efficiency
                )
                basis = 'confirmed without a pending advisory - default depth applied'

            event = IrrigationEventModel(
                field_id=field.id,
                timestamp=datetime.now(timezone.utc),
                depth_applied_mm=net_depth,
                duration_minutes=duration,
                zone=event_zone,
                source="whatsapp_reply",
                notes=(f"Confirmed by grower via chat | net {net_depth:.1f}mm, "
                       f"gross {gross_depth:.1f}mm at {field.irrigation_efficiency:.0%} efficiency | {basis}")
            )
            session.add(event)

            if alert is not None:
                alert.status = "ACCEPTED"
                session.add(alert)

            # Only update sensor state for a simulated probe that actually carries a
            # reading. Real probes report their own soil moisture; a chat message is
            # not a measurement.
            if sensor and sensor.is_simulated and sensor.last_moisture_pct is not None:
                soil_params = WaterBalanceEngine.get_soil_params(field.soil_key)
                fc = float(soil_params.get("field_capacity_pct", 22.0))
                sensor.last_moisture_pct = min(fc, sensor.last_moisture_pct + calculate_added_vwc(net_depth))
                session.add(sensor)

            session.commit()
            logger.info(f"[IRRIGATION LOGGED] Field: {field.name} | Net Depth: {net_depth}mm via chat")
            return WhatsAppFormatter.format_confirmation_reply(
                field.name, net_depth, duration,
                gross_depth_mm=gross_depth,
                efficiency=field.irrigation_efficiency,
                language=lang
            )

        # 4. Handle DELAY / SNOOZE / PAUSE
        # NOTE: this branch is intentionally evaluated BEFORE the WATER command.
        if re.search(r'\b(DELAY|PAUSE|SNOOZE|SPÄTER)\b', action):
            days_match = re.search(r'(\d+)\s*(?:D|DAY|DAYS|TAGE)?', action)
            pause_days = int(days_match.group(1)) if days_match else 1
            pause_days = min(14, max(1, pause_days))

            field.paused_until = datetime.now(timezone.utc) + timedelta(days=pause_days)
            session.add(field)

            alert = session.exec(
                select(AdvisoryAlertModel)
                .where(AdvisoryAlertModel.field_id == field.id)
                .order_by(AdvisoryAlertModel.timestamp.desc())
            ).first()
            if alert and alert.status == 'PENDING':
                alert.status = 'SNOOZED'
                session.add(alert)

            session.commit()
            logger.info(f"[ADVISORY POSTPONED] Field: {field.name} paused for {pause_days} day(s)")
            return WhatsAppFormatter.format_delay_reply(
                field.name, pause_days, field.paused_until.strftime('%b %d'),
                language=normalize_language(getattr(field, 'language', 'en'))
            )

        # 5. Handle custom WATER <depth> (e.g. "WATER 15MM", "GEWÄSSERT 15", "15MM").
        # A keyword OR an explicit MM unit is mandatory - a bare number must never be
        # interpreted as a watering depth.
        water_match = re.fullmatch(
            r'(?:(?:WATER|WASSER|GEWÄSSERT)\s*(?P<kw>\d+(?:[.,]\d+)?)\s*MM?|(?P<unit>\d+(?:[.,]\d+)?)\s*MM)',
            action
        )
        if water_match:
            raw_depth = water_match.group('kw') or water_match.group('unit')
            gross_depth = float(raw_depth.replace(',', '.'))
            if gross_depth > 0:
                # A grower reports what they ran (GROSS). Only the efficient share
                # reaches the root zone, so the net depth is what we log and model.
                net_depth = WaterBalanceEngine.calculate_net_depth_mm(
                    gross_depth_mm=gross_depth,
                    irrigation_efficiency=field.irrigation_efficiency
                )
                duration = WaterBalanceEngine.calculate_irrigation_duration_min(
                    net_depth, field.application_rate_mm_h
                )

                event = IrrigationEventModel(
                    field_id=field.id,
                    timestamp=datetime.now(timezone.utc),
                    depth_applied_mm=net_depth,
                    duration_minutes=duration,
                    zone=payload_zone,
                    source="whatsapp_custom_command",
                    notes=(f"Custom logged depth: gross {gross_depth:.1f}mm, "
                           f"net {net_depth:.1f}mm at {field.irrigation_efficiency:.0%} efficiency")
                )
                session.add(event)

                if sensor and sensor.is_simulated and sensor.last_moisture_pct is not None:
                    soil_params = WaterBalanceEngine.get_soil_params(field.soil_key)
                    fc = float(soil_params.get("field_capacity_pct", 22.0))
                    sensor.last_moisture_pct = min(fc, sensor.last_moisture_pct + calculate_added_vwc(net_depth))
                    session.add(sensor)

                session.commit()
                logger.info(f"[CUSTOM WATER LOGGED] Field: {field.name} | Gross: {gross_depth}mm | Net: {net_depth:.1f}mm")
                return WhatsAppFormatter.format_confirmation_reply(
                    field.name, net_depth, duration,
                    gross_depth_mm=gross_depth,
                    efficiency=field.irrigation_efficiency,
                    language=normalize_language(getattr(field, 'language', 'en'))
                )

        # Default fallback
        return (
            f"👋 Hi {field.farmer_name}! Received: \"{message_body}\".\n"
            "Reply *DONE* to confirm watering, *STATUS* for soil levels, *DELAY 1D* to postpone, or *HELP* for command list."
        )

    @classmethod
    def handle_telegram_update(cls, session: Session, update: Dict[str, Any]) -> Dict[str, Any]:
        """Processes Telegram webhook update (message or callback_query) and returns response payload."""
        from .telegram_client import TelegramBotClient
        telegram_client = TelegramBotClient()

        # Telegram retries updates it did not see acknowledged. A repeated update id is
        # ignored, so WATER/DONE/DELAY cannot be applied twice.
        if not _claim_telegram_update(session, update):
            return {'status': 'ignored', 'reason': 'duplicate_update'}

        # 1. Handle Inline Keyboard Button Click
        if "callback_query" in update:
            cb = update["callback_query"]
            cb_id = cb.get("id", "")
            chat_id = str(cb.get("message", {}).get("chat", {}).get("id"))
            action = cb.get("data", "")

            if cb_id:
                telegram_client.answer_callback_query(cb_id, text=f"Recorded: {action}")

            reply_text = cls.handle_incoming_message(session, chat_id, action)
            # Replies are markdown in the catalogue; Telegram is sent HTML so that a
            # field name containing '&' or '<' cannot make the API reject the message.
            dispatch_result = telegram_client.send_message(chat_id, to_telegram_html(reply_text))
            return {
                "status": "ok",
                "type": "callback_query",
                "action": action,
                "reply": reply_text,
                "dispatch": dispatch_result
            }

        # 2. Handle Direct Text Message
        if "message" in update:
            msg = update["message"]
            chat_id = str(msg.get("chat", {}).get("id"))
            text = msg.get("text", "")

            reply_text = cls.handle_incoming_message(session, chat_id, text)
            dispatch_result = telegram_client.send_message(chat_id, to_telegram_html(reply_text))
            return {
                "status": "ok",
                "type": "message",
                "reply": reply_text,
                "dispatch": dispatch_result
            }

        return {"status": "ignored", "reason": "No supported message or callback_query in update"}
