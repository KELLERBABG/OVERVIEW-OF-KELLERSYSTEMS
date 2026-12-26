"""Centralised advisory dispatch: retry, persistence and an audit trail.

Every outbound message attempt is written to the ``dispatch_logs`` table, so a
failed delivery to a grower is visible in the API instead of disappearing into the
log file. The scheduler and the manual "Dispatch Advisory" button both go through
this service, which keeps the behaviour identical.

Delivery semantics are explicit: ``delivered`` is true only when at least one
channel actually sent the message and no channel failed. A simulated send is not a
delivery, and a block with no configured channel is an error, not a success.
"""
import time
from dataclasses import dataclass, field
from typing import Any, Dict, List, Optional

from sqlmodel import Session

from ..core.advisor import AdvisoryDecision, WeatherForecastSummary
from ..core.logger import logger
from ..core.metrics import inc
from ..core.models import AdvisoryAlertModel, DispatchLogModel, FieldModel
from .formatter import WhatsAppFormatter
from .telegram_client import TelegramBotClient
from .twilio_client import TwilioWhatsAppClient


@dataclass
class DispatchResult:
    """Outcome of a dispatch across all configured channels."""
    telegram: Dict[str, Any] = field(default_factory=dict)
    whatsapp: Dict[str, Any] = field(default_factory=dict)
    attempts: int = 0
    failures: int = 0
    sent: int = 0
    simulated: int = 0
    skipped: List[str] = field(default_factory=list)
    error: Optional[str] = None

    @property
    def delivered(self) -> bool:
        """True only when a real channel accepted the message and nothing failed."""
        return self.sent > 0 and self.failures == 0

    @property
    def all_simulated(self) -> bool:
        return self.sent == 0 and self.simulated > 0 and self.failures == 0

    def to_dict(self) -> Dict[str, Any]:
        return {
            'telegram': self.telegram,
            'whatsapp': self.whatsapp,
            'attempts': self.attempts,
            'failures': self.failures,
            'sent': self.sent,
            'simulated': self.simulated,
            'skipped': self.skipped,
            'delivered': self.delivered,
            'all_simulated': self.all_simulated,
            'error': self.error,
        }


class AdvisoryDispatcher:
    """Sends an advisory to every configured channel, with retry and persistence."""

    MAX_ATTEMPTS = 3
    RETRY_BACKOFF_SECONDS = 2

    @classmethod
    def _template_variables(cls, field: FieldModel, decision: AdvisoryDecision) -> Dict[str, str]:
        """Variables for a pre-approved WhatsApp utility template.

        Positional keys are the convention used by Twilio Content templates. The
        dispatcher passes them only when a Content SID is configured, so free-form
        sandbox messages remain unchanged.
        """
        return {
            '1': field.name[:60],
            '2': f'{decision.gross_depth_mm:.1f}',
            '3': decision.optimal_start_time,
        }

    @classmethod
    def dispatch(
        cls,
        session: Session,
        field: FieldModel,
        alert: Optional[AdvisoryAlertModel],
        decision: AdvisoryDecision,
        weather: WeatherForecastSummary
    ) -> DispatchResult:
        result = DispatchResult()
        whatsapp_text = WhatsAppFormatter.format_daily_advisory(field, decision, weather)
        content_variables = cls._template_variables(field, decision)

        # --- Telegram (primary, zero fee) ---
        if field.farmer_chat_id:
            tg_text, tg_markup = WhatsAppFormatter.format_telegram_advisory(field, decision, weather)
            outcome, attempts = cls._send_with_retry(
                lambda: TelegramBotClient().send_message(
                    field.farmer_chat_id, tg_text, reply_markup=tg_markup
                )
            )
            result.telegram = outcome
            result.attempts += attempts
            cls._account(result, outcome, 'telegram')
            cls._log(session, field, alert, 'telegram', field.farmer_chat_id, outcome, attempts)
        else:
            result.skipped.append('telegram')
            cls._log(session, field, alert, 'telegram', '', {'status': 'skipped', 'reason': 'no_farmer_chat_id'}, 0)

        # --- WhatsApp (legacy fallback) ---
        if field.farmer_phone:
            outcome, attempts = cls._send_with_retry(
                lambda: TwilioWhatsAppClient().send_message(
                    field.farmer_phone, whatsapp_text, content_variables=content_variables
                )
            )
            result.whatsapp = outcome
            result.attempts += attempts
            cls._account(result, outcome, 'whatsapp')
            cls._log(session, field, alert, 'whatsapp', field.farmer_phone, outcome, attempts)
        else:
            result.skipped.append('whatsapp')
            cls._log(session, field, alert, 'whatsapp', '', {'status': 'skipped', 'reason': 'no_farmer_phone'}, 0)

        if not result.sent and not result.simulated and not result.failures:
            # Neither a chat id nor a phone number exists. This is a configuration
            # error, not a delivery, and the grower is not being notified.
            result.error = 'no_recipient'
        elif result.simulated and not result.sent:
            # Every configured channel only simulated the message. Surface it loudly:
            # in an irrigation product a silent non-delivery costs the crop.
            result.error = 'simulated_only'
            logger.error(
                f"[DISPATCH NOT DELIVERED] Field '{field.name}': every configured channel is "
                f"in simulation mode. Configure TELEGRAM_BOT_TOKEN or Twilio credentials."
            )
        if result.error:
            inc('terraflux_dispatch_undelivered_total', {'reason': result.error})
        return result

    @classmethod
    def _account(cls, result: DispatchResult, outcome: Dict[str, Any], channel: str) -> None:
        status = (outcome or {}).get('status', 'unknown')
        if status in ('error', 'exception'):
            result.failures += 1
            inc('terraflux_dispatch_total', {'channel': channel, 'status': 'failed'})
        elif status == 'sent':
            result.sent += 1
            inc('terraflux_dispatch_total', {'channel': channel, 'status': 'sent'})
        elif status == 'simulated':
            result.simulated += 1
            inc('terraflux_dispatch_total', {'channel': channel, 'status': 'simulated'})
        else:
            inc('terraflux_dispatch_total', {'channel': channel, 'status': 'unknown'})

    @classmethod
    def _send_with_retry(cls, send) -> tuple:
        """Run a send function, retrying transient failures.

        Returns ``(outcome, attempts)``. Only 'error' and 'exception' outcomes are
        retried - a 'skipped' or 'simulated' result is a valid, final answer.
        """
        outcome: Dict[str, Any] = {'status': 'unknown'}
        attempts = 0
        for attempt in range(1, cls.MAX_ATTEMPTS + 1):
            attempts = attempt
            try:
                outcome = send() or {'status': 'unknown'}
            except Exception as exc:  # transport level failure
                outcome = {'status': 'exception', 'error': str(exc)}
            if outcome.get('status') not in ('error', 'exception'):
                return outcome, attempts
            if attempt < cls.MAX_ATTEMPTS:
                logger.warning(f"[DISPATCH] Attempt {attempt} failed ({outcome.get('status')}) - retrying")
                time.sleep(cls.RETRY_BACKOFF_SECONDS * attempt)
        logger.error(f"[DISPATCH] Giving up after {attempts} attempts: {outcome}")
        return outcome, attempts

    @classmethod
    def _log(
        cls,
        session: Session,
        field: FieldModel,
        alert: Optional[AdvisoryAlertModel],
        channel: str,
        target: str,
        outcome: Dict[str, Any],
        attempts: int
    ) -> None:
        """Persist one delivery attempt."""
        status = outcome.get('status', 'unknown')
        if status in ('error', 'exception', 'unknown'):
            status = 'failed'
        detail = None
        if status == 'failed':
            detail = str(outcome.get('detail') or outcome.get('error') or 'unknown error')[:500]
        elif status == 'skipped':
            detail = str(outcome.get('reason') or 'skipped')[:200]

        entry = DispatchLogModel(
            field_id=field.id,
            alert_id=alert.id if alert else None,
            channel=channel,
            target=target,
            status=status,
            detail=detail,
            attempts=attempts
        )
        session.add(entry)
        try:
            session.commit()
        except Exception as exc:
            session.rollback()
            logger.error(f"[DISPATCH] Could not persist the dispatch log entry: {exc}")
