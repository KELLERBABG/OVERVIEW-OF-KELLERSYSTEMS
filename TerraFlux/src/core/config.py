"""Centralized 12-Factor Application Configuration and Environment Validation."""
from typing import List, Optional
from pydantic import Field
from pydantic_settings import BaseSettings, SettingsConfigDict


class AppSettings(BaseSettings):
    """Production settings loaded from environment or .env file."""
    model_config = SettingsConfigDict(
        env_file='.env',
        env_file_encoding='utf-8',
        extra='ignore'
    )

    # Core Environment
    ENVIRONMENT: str = Field(default='development', description='development, staging, or production')
    SECRET_KEY: str = Field(default='fieldsense-dev-insecure-secret-key-change-me', description='API Secret')
    DATABASE_URL: str = Field(default='sqlite:///fieldsense.db', description='Database connection string')

    # Bootstrap administrator. There is deliberately no default password: a published
    # administrator credential is an account takeover waiting to happen.
    ADMIN_EMAIL: str = Field(default='admin@terraflux.ag', description='Bootstrap administrator email')
    ADMIN_PASSWORD: Optional[str] = Field(
        default=None,
        description='Bootstrap administrator password. Required in production for the first boot.'
    )
    # Demo fields/telemetry are useful for evaluation, never for a real deployment.
    SEED_DEMO_DATA: Optional[bool] = Field(
        default=None,
        description='Seed demo fields and telemetry. Defaults to true outside production.'
    )

    # Security & CORS
    CORS_ORIGINS: List[str] = Field(default=['*'], description='Allowed origins for CORS')
    TTN_WEBHOOK_SECRET: Optional[str] = Field(default=None, description='Pre-shared secret for TTN IoT uplinks')
    ENFORCE_WEBHOOK_AUTH: bool = Field(default=False, description='Strictly enforce Twilio, Telegram & TTN webhook auth')
    # Test-only escape hatch. It must never be enabled on a reachable deployment: without
    # it every inbound webhook fails closed when its secret is not configured.
    ALLOW_UNVERIFIED_WEBHOOKS: bool = Field(
        default=False,
        description='Accept webhooks without a configured secret. Only for isolated test runs.'
    )
    # Only trust X-Forwarded-For when the TCP peer is one of these addresses (the local
    # reverse proxy). Otherwise any client could forge its own rate-limit identity.
    TRUSTED_PROXIES: List[str] = Field(
        default=['127.0.0.1', '::1'],
        description='Proxy addresses whose X-Forwarded-For header is trusted'
    )
    PUBLIC_BASE_URL: Optional[str] = Field(
        default=None,
        description='Public origin of the API (e.g. https://api.example.com) used for webhook signature checks'
    )
    METRICS_TOKEN: Optional[str] = Field(
        default=None,
        description='When set, /metrics requires this bearer token'
    )

    # Twilio WhatsApp Configuration (Legacy / Alternative)
    TWILIO_ACCOUNT_SID: Optional[str] = Field(default=None, description='Twilio Account SID')
    TWILIO_AUTH_TOKEN: Optional[str] = Field(default=None, description='Twilio Auth Token')
    TWILIO_WHATSAPP_FROM: str = Field(default='whatsapp:+14155238886', description='Twilio WhatsApp sender')
    TWILIO_ADVISORY_CONTENT_SID: Optional[str] = Field(default=None, description='Pre-approved WhatsApp Utility Content SID for 24h window')
    META_APP_SECRET: Optional[str] = Field(
        default=None,
        description='Meta (Facebook) App Secret used to verify X-Hub-Signature-256 on Cloud API webhooks'
    )

    # Telegram Bot Configuration (Recommended / Zero-Fee)
    TELEGRAM_BOT_TOKEN: Optional[str] = Field(default=None, description='Telegram Bot Token from @BotFather')
    TELEGRAM_BOT_USERNAME: Optional[str] = Field(
        default=None, description='Your bot username used in t.me deep links; no shared default'
    )
    TELEGRAM_WEBHOOK_SECRET: Optional[str] = Field(default=None, description='Secret token for Telegram webhook verification')

    # Agronomy & External Services
    OPEN_METEO_API_KEY: Optional[str] = Field(default=None, description='Optional commercial API key for Open-Meteo')
    WEATHER_CACHE_TTL_SECONDS: int = Field(default=14400, description='Weather forecast cache TTL (4h)')
    AUTO_SCHEDULER_ENABLED: bool = Field(default=True, description='Enable background daily advisory scheduler')
    SIMULATOR_ENABLED: Optional[bool] = Field(
        default=None,
        description='Expose the authenticated dashboard simulator/simulation tools; '
                    'defaults to on in development and off in production'
    )
    LOG_LEVEL: str = Field(default='INFO', description='Logging level')
    # A reading older than this is not a basis for irrigation advice. The advisor refuses
    # to recommend water from a stale probe instead of silently extrapolating.
    MAX_READING_AGE_HOURS: float = Field(default=36.0, description='Maximum age of a probe reading used for advice')
    # Invite links are bearer credentials: 256 bits of entropy, short lifetime, single use.
    INVITE_TOKEN_TTL_HOURS: int = Field(default=72, description='Lifetime of a Telegram invite token')

    # Authentication hardening
    PASSWORD_MIN_LENGTH: int = Field(default=8, description='Minimum password length for registration')
    LOGIN_MAX_FAILURES: int = Field(default=5, description='Failed logins before the account is locked')
    LOGIN_LOCK_SECONDS: int = Field(default=900, description='Account lockout duration after too many failures')
    LOGIN_RATE_LIMIT_PER_MINUTE: int = Field(default=20, description='Login attempts per IP per minute')
    REGISTER_RATE_LIMIT_PER_HOUR: int = Field(default=10, description='Registrations per IP per hour')
    API_RATE_LIMIT_PER_MINUTE: int = Field(default=120, description='Authenticated API calls per user per minute')
    WEBHOOK_RATE_LIMIT_PER_MINUTE: int = Field(default=600, description='Webhook calls per IP per minute')
    ACCESS_TOKEN_HOURS: int = Field(default=72, description='Bearer token lifetime in hours')

    # Actuation (valve control)
    VALVE_CONTROLLER_URL: Optional[str] = Field(
        default=None,
        description='Base URL of the valve gateway. Leave empty to keep the simulated controller.'
    )
    VALVE_CONTROLLER_TOKEN: Optional[str] = Field(default=None, description='Bearer token for the valve gateway')
    AUTO_ACTUATION_ENABLED: bool = Field(
        default=False,
        description='Let the scheduler open the valve automatically after the advisory. Off by default.'
    )
    ESCALATION_AFTER_HOURS: int = Field(
        default=6,
        description='Hours after which an unconfirmed critical advisory is escalated to the second contact.'
    )

    @property
    def is_production(self) -> bool:
        return self.ENVIRONMENT.lower() == 'production'

    @property
    def seed_demo_data(self) -> bool:
        if self.SEED_DEMO_DATA is None:
            return not self.is_production
        return bool(self.SEED_DEMO_DATA)

    @property
    def webhook_auth_required(self) -> bool:
        """True when inbound webhooks must be cryptographically authenticated."""
        return bool(self.ENFORCE_WEBHOOK_AUTH or self.is_production)

    @property
    def simulator_enabled(self) -> bool:
        """Explicit setting wins; otherwise demos are on in development only."""
        if self.SIMULATOR_ENABLED is not None:
            return self.SIMULATOR_ENABLED
        # Demo tools are for local development only; staging and production are both
        # treated as non-development and therefore closed by default.
        return (self.ENVIRONMENT or '').strip().lower() == 'development'

    @property
    def delivery_channel_configured(self) -> bool:
        """True when at least one real outbound channel has credentials."""
        telegram = bool(self.TELEGRAM_BOT_TOKEN)
        whatsapp = bool(self.TWILIO_ACCOUNT_SID and self.TWILIO_AUTH_TOKEN)
        return telegram or whatsapp

    def telegram_deep_link(self, token: Optional[str]) -> Optional[str]:
        if not token or not self.TELEGRAM_BOT_USERNAME:
            return None
        username = self.TELEGRAM_BOT_USERNAME.lstrip('@')
        return f"https://t.me/{username}?start={token}"


# Singleton instance
settings = AppSettings()
