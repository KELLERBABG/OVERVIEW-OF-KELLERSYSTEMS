"""SQLite / Postgres Database Engine with WAL Mode, Connection Pooling and Seed Data."""
import secrets
from datetime import datetime, timedelta, timezone
from typing import Generator, Optional
from sqlalchemy import event
from sqlmodel import SQLModel, create_engine, Session, select
from ..core.config import settings
from ..core.logger import logger
from ..core.security import hash_password, verify_password
from ..core.models import (
    UserModel,
    FieldModel,
    SensorModel,
    TelemetryReadingModel,
    IrrigationEventModel
)

DATABASE_URL = settings.DATABASE_URL

# Chat ids that older seed revisions assigned to every field. They are placeholders,
# not real Telegram chat ids, and must never be shared between two fields.
LEGACY_PLACEHOLDER_CHAT_IDS = {'123456789'}
# The credential that older revisions published on the login page. If it is still in
# use it is revoked: a random one-time password replaces it in development, and the
# account is disabled in production until ADMIN_PASSWORD is supplied.
LEGACY_ADMIN_PASSWORD = 'kaiserstuhl2026'

connect_args = {'check_same_thread': False, 'timeout': 15} if 'sqlite' in DATABASE_URL else {}
engine = create_engine(
    DATABASE_URL,
    echo=False,
    connect_args=connect_args,
    pool_pre_ping=True
)

# Enable WAL Mode and busy timeout on SQLite to eliminate 'database is locked' errors
if 'sqlite' in DATABASE_URL:
    @event.listens_for(engine, 'connect')
    def set_sqlite_pragma(dbapi_connection, connection_record):
        cursor = dbapi_connection.cursor()
        try:
            cursor.execute('PRAGMA journal_mode=WAL')
            cursor.execute('PRAGMA synchronous=NORMAL')
            cursor.execute('PRAGMA busy_timeout=5000')
        finally:
            cursor.close()


def _sqlite_columns(cursor, table: str) -> set:
    cursor.execute(f"PRAGMA table_info({table})")
    return {row[1] for row in cursor.fetchall()}


def _add_columns(cursor, conn, table: str, columns) -> bool:
    """Add missing SQLite columns. Returns True when the schema changed."""
    existing = _sqlite_columns(cursor, table)
    if not existing:
        return False
    changed = False
    for column, ddl in columns:
        if column not in existing:
            logger.info(f"[MIGRATION] Adding missing column '{column}' to '{table}' table")
            cursor.execute(f"ALTER TABLE {table} ADD COLUMN {column} {ddl}")
            changed = True
    if changed:
        conn.commit()
    return changed


def _run_migrations():
    """Ensure newly added columns exist in existing SQLite databases.

    Alembic remains the schema authority for Postgres and for a clean install; this
    helper only keeps an already-populated SQLite file usable across upgrades.
    """
    if 'sqlite' not in str(engine.url):
        return
    try:
        with engine.connect() as conn:
            raw_conn = conn.connection
            cursor = raw_conn.cursor()
            try:
                _add_columns(cursor, raw_conn, 'fields', (
                    ('paused_until', 'DATETIME DEFAULT NULL'),
                    ('farmer_chat_id', 'TEXT DEFAULT NULL'),
                    ('user_id', 'INTEGER DEFAULT NULL'),
                    ('invite_token', 'TEXT DEFAULT NULL'),
                    ('timezone', "TEXT DEFAULT 'Europe/Berlin'"),
                    ('language', "TEXT DEFAULT 'en'"),
                    ('quiet_hours_start', 'TEXT DEFAULT NULL'),
                    ('quiet_hours_end', 'TEXT DEFAULT NULL'),
                    ('digest_enabled', 'BOOLEAN DEFAULT 0'),
                    ('digest_day', 'INTEGER DEFAULT 0'),
                    ('digest_hour', 'INTEGER DEFAULT 8'),
                    ('escalation_phone', 'TEXT DEFAULT NULL'),
                    ('invite_token_expires_at', 'DATETIME DEFAULT NULL'),
                    ('invite_token_used_at', 'DATETIME DEFAULT NULL'),
                ))

                _add_columns(cursor, raw_conn, 'users', (
                    ('token_version', 'INTEGER DEFAULT 1'),
                    ('must_change_password', 'BOOLEAN DEFAULT 0'),
                    ('last_login_at', 'DATETIME DEFAULT NULL'),
                ))

                _add_columns(cursor, raw_conn, 'sensors', (
                    ('zone', 'TEXT DEFAULT NULL'),
                    ('moisture_15cm_pct', 'REAL'),
                    ('moisture_30cm_pct', 'REAL'),
                    ('moisture_60cm_pct', 'REAL'),
                    ('soil_ec_us_cm', 'REAL'),
                    ('deep_percolation', 'BOOLEAN DEFAULT 0'),
                    ('valve_id', 'TEXT DEFAULT NULL'),
                    ('last_reading_source', 'TEXT DEFAULT NULL'),
                    ('last_measurement_at', 'DATETIME DEFAULT NULL'),
                ))
                cursor.execute('CREATE INDEX IF NOT EXISTS ix_sensors_zone ON sensors (zone)')

                _add_columns(cursor, raw_conn, 'advisory_alerts', (
                    ('recommended_gross_mm', 'REAL DEFAULT 0.0'),
                    ('zone', 'TEXT DEFAULT NULL'),
                    ('urgency', "TEXT DEFAULT 'NONE'"),
                ))
                cursor.execute('CREATE INDEX IF NOT EXISTS ix_advisory_alerts_zone ON advisory_alerts (zone)')
                cursor.execute('CREATE INDEX IF NOT EXISTS ix_advisory_alerts_urgency ON advisory_alerts (urgency)')

                _add_columns(cursor, raw_conn, 'irrigation_events', (
                    ('zone', 'TEXT DEFAULT NULL'),
                ))
                cursor.execute('CREATE INDEX IF NOT EXISTS ix_irrigation_events_zone ON irrigation_events (zone)')

                _add_columns(cursor, raw_conn, 'telemetry_readings', (
                    ('source', "TEXT DEFAULT 'ttn'"),
                    ('moisture_15cm_pct', 'REAL'),
                    ('moisture_30cm_pct', 'REAL'),
                    ('moisture_60cm_pct', 'REAL'),
                    ('soil_ec_us_cm', 'REAL'),
                    ('deep_percolation', 'BOOLEAN DEFAULT 0'),
                ))

                # Backfill the measurement timestamp for rows written before it existed.
                # The durable evidence is the newest telemetry row; last_seen may
                # already have been moved forward by a battery-only heartbeat on an
                # old installation. Fall back to last_seen only when no history exists.
                cursor.execute(
                    'UPDATE sensors SET last_measurement_at = COALESCE('
                    '(SELECT MAX(timestamp) FROM telemetry_readings '
                    ' WHERE telemetry_readings.sensor_id = sensors.id), last_seen) '
                    'WHERE last_measurement_at IS NULL AND last_moisture_pct IS NOT NULL'
                )

                # A unique invite token index makes guessing a token a 2^256 problem and
                # prevents two blocks from sharing one onboarding link. The original
                # schema had a non-unique index under a different name; replace it with
                # the index name the model declares so Alembic sees no drift.
                try:
                    cursor.execute('DROP INDEX IF EXISTS ix_field_invite_token')
                    cursor.execute('DROP INDEX IF EXISTS ix_fields_invite_token_unique')
                    cursor.execute(
                        'CREATE UNIQUE INDEX IF NOT EXISTS ix_fields_invite_token '
                        'ON fields (invite_token)'
                    )
                    raw_conn.commit()
                except Exception as exc:
                    logger.warning(f"[MIGRATION] Could not create the unique invite-token index: {exc}")
            finally:
                cursor.close()
    except Exception as e:
        logger.warning(f"[MIGRATION WARNING] Auto-migration check encountered an issue: {e}")


def create_db_and_tables():
    SQLModel.metadata.create_all(engine)
    _run_migrations()
    seed_initial_data()


def get_session() -> Generator[Session, None, None]:
    with Session(engine) as session:
        yield session


def _revoke_other_legacy_admins(session: Session, keep_id: Optional[int] = None) -> None:
    """Disable every administrator still using the retired published password.

    Scanning by configured email alone lets an old administrator survive an
    ``ADMIN_EMAIL`` change (or a second seeded admin) with the public credential.
    """
    changed = False
    for account in session.exec(select(UserModel).where(UserModel.role == 'admin')).all():
        if account.id == keep_id or not account.is_active:
            continue
        if verify_password(LEGACY_ADMIN_PASSWORD, account.hashed_password):
            account.is_active = False
            changed = True
            logger.critical(
                "[SECURITY] Disabled an administrator account because it still used the "
                "retired published password."
            )
    if changed:
        session.commit()


def ensure_bootstrap_admin(session: Session) -> Optional[UserModel]:
    """Create or reconcile the bootstrap administrator.

    There is no published default password. Outside production a random one-time
    password is generated and logged once; inside production the operator must supply
    ``ADMIN_PASSWORD`` for the first boot. An account that still carries the old public
    password is flagged and forced through a password change.
    """
    email = (settings.ADMIN_EMAIL or 'admin@terraflux.ag').strip().lower()
    admin = session.exec(select(UserModel).where(UserModel.email == email)).first()
    requested_password = settings.ADMIN_PASSWORD
    strong_password = bool(
        requested_password
        and len(requested_password) >= 12
        and requested_password != LEGACY_ADMIN_PASSWORD
    )

    if admin is not None:
        changed = False
        if strong_password and verify_password(LEGACY_ADMIN_PASSWORD, admin.hashed_password):
            # Migrate an installation that still uses the credential published by
            # earlier revisions to the operator-supplied password.
            # Never write a weak operator password over the legacy credential: if the
            # startup check then rejects it, the weak password would remain valid.
            admin.hashed_password = hash_password(requested_password)
            admin.must_change_password = False
            # Recover an account disabled by an earlier legacy-credential boot.
            admin.is_active = True
            changed = True
            logger.warning("[SEED] Replaced the legacy public administrator password with ADMIN_PASSWORD")
        elif verify_password(LEGACY_ADMIN_PASSWORD, admin.hashed_password):
            # The published credential must stop working, not merely be "flagged".
            # Production always supplies ADMIN_PASSWORD (the lifespan check enforces
            # it); if it is somehow absent, disable the account rather than leave a
            # public password able to sign in.
            if settings.is_production:
                admin.is_active = False
                logger.critical(
                    "[SECURITY] The administrator account still used the published legacy "
                    "password. The account has been disabled; set ADMIN_PASSWORD and "
                    "restart to provision a working administrator."
                )
            else:
                replacement = secrets.token_urlsafe(18)
                admin.hashed_password = hash_password(replacement)
                admin.must_change_password = True
                logger.warning(
                    "[SECURITY] The published legacy administrator password was revoked. "
                    "One-time password for '%s': %s - change it on first login.",
                    email, replacement
                )
            changed = True
        if changed:
            session.add(admin)
            session.commit()
            session.refresh(admin)
        _revoke_other_legacy_admins(session, admin.id)
        return admin

    password = requested_password
    generated = False
    if not strong_password:
        if settings.is_production:
            logger.error(
                "[SEED] ADMIN_PASSWORD is missing or too weak (minimum 12 characters "
                "and not the retired published password). No administrator was created."
            )
            _revoke_other_legacy_admins(session)
            return None
        if requested_password is not None:
            logger.warning(
                "[SEED] ADMIN_PASSWORD is too weak for production; generating a one-time "
                "development password instead."
            )
        password = secrets.token_urlsafe(18)
        generated = True

    admin = UserModel(
        email=email,
        hashed_password=hash_password(password),
        full_name='TerraFlux Administrator',
        role='admin',
        is_active=True,
        must_change_password=generated,
    )
    session.add(admin)
    session.commit()
    session.refresh(admin)
    _revoke_other_legacy_admins(session, admin.id)
    if generated:
        logger.warning(
            "[SEED] Created the bootstrap administrator with a one-time password: %s "
            "- change it on first login.", password
        )
    else:
        logger.info("[SEED] Created the bootstrap administrator from ADMIN_PASSWORD")
    return admin


def seed_initial_data():
    with Session(engine) as session:
        admin_user = ensure_bootstrap_admin(session)
        if admin_user is None:
            return

        existing_fields = session.exec(select(FieldModel)).all()
        if existing_fields:
            changed_any = False
            for f in existing_fields:
                if f.user_id is None:
                    f.user_id = admin_user.id
                    changed_any = True
                if not getattr(f, 'timezone', None):
                    f.timezone = 'Europe/Berlin'
                    changed_any = True
                # A field from an older seed may carry a weak, non-expiring token, and
                # a schema upgrade revokes the old 8-character links. Issue a fresh
                # strong link rather than leave onboarding with no credential at all.
                if not f.invite_token or len(f.invite_token) < 24 or not f.invite_token_is_valid():
                    f.rotate_invite_token(settings.INVITE_TOKEN_TTL_HOURS)
                    changed_any = True
                if changed_any:
                    session.add(f)
            if changed_any:
                session.commit()
                logger.info("[SEED] Backfilled field ownership, timezone and invite tokens")

            # Repair legacy Telegram chat-id collisions. Only the legacy placeholder is
            # repaired - chat ids that a grower actually linked through /start are never
            # touched, because several blocks may legitimately share one chat.
            collision_fixed = False
            for f in existing_fields:
                if f.farmer_chat_id in LEGACY_PLACEHOLDER_CHAT_IDS:
                    logger.info(
                        f"[SEED] Field '{f.name}' still carries the legacy placeholder chat id "
                        f"'{f.farmer_chat_id}' - assigning a unique placeholder"
                    )
                    f.farmer_chat_id = str(900000000 + int(f.id or 0))
                    session.add(f)
                    collision_fixed = True
            if collision_fixed:
                session.commit()
            return

        if not settings.seed_demo_data:
            logger.info("[SEED] Demo data is disabled; only the administrator account was provisioned.")
            return

        # Seed Field 1: Vineyard Block A (Baden, Germany)
        vineyard = FieldModel(
            user_id=admin_user.id,
            name='Kaiserstuhl Vineyard (Block A - Spätburgunder)',
            location_name='Ihringen am Kaiserstuhl, Baden-Württemberg',
            latitude=48.0438,
            longitude=7.6481,
            area_ha=14.5,
            crop_key='grapevine',
            growth_stage='mid_season',
            soil_key='sandy_loam',
            timezone='Europe/Berlin',
            drip_emitter_spacing_m=0.5,
            drip_emitter_lph=2.0,
            drip_line_spacing_m=2.0,
            irrigation_efficiency=0.90,
            farmer_name='Stefan Becker',
            farmer_phone='+4915123456789',
            farmer_chat_id='900000001',
            daily_alert_hour=19,
            active=True
        )
        vineyard.rotate_invite_token(settings.INVITE_TOKEN_TTL_HOURS)
        session.add(vineyard)
        session.commit()
        session.refresh(vineyard)

        # Seed Sensor 1 (explicitly a simulated demo probe - never presented as measured)
        sensor1 = SensorModel(
            deveui='2CF7F1C044300001',
            name='Probe-Vineyard-North (demo)',
            field_id=vineyard.id,
            model_type='Dragino-LSE01',
            install_depth_cm=40,
            battery_volts=3.64,
            last_moisture_pct=19.4,
            last_temp_c=22.8,
            last_seen=datetime.now(timezone.utc),
            last_measurement_at=datetime.now(timezone.utc),
            last_reading_source='simulation',
            is_simulated=True
        )
        session.add(sensor1)
        session.commit()
        session.refresh(sensor1)

        # Seed historical telemetry for past 7 days
        base_time = datetime.now(timezone.utc) - timedelta(days=7)
        for d in range(7):
            moisture = 23.5 - (d * 0.6)  # gradual drying
            for h in (8, 14, 20):
                t_point = base_time + timedelta(days=d, hours=h)
                session.add(TelemetryReadingModel(
                    sensor_id=sensor1.id,
                    timestamp=t_point,
                    soil_moisture_pct=round(moisture, 1),
                    soil_temp_c=round(19.0 + (h - 8) * 0.8, 1),
                    battery_volts=3.65,
                    rssi=-78,
                    snr=8.5,
                    source='simulation'
                ))

        # Seed a past irrigation event
        session.add(IrrigationEventModel(
            field_id=vineyard.id,
            timestamp=datetime.now(timezone.utc) - timedelta(days=8),
            depth_applied_mm=12.0,
            duration_minutes=135,
            source='whatsapp_reply',
            notes='Scheduled mid-season top-up (demo data)'
        ))

        # Seed Field 2: Apple Orchard (Wachau)
        orchard = FieldModel(
            user_id=admin_user.id,
            name='Wachau Apple Orchard (Gala)',
            location_name='Spitz an der Donau, Austria',
            latitude=48.3667,
            longitude=15.4167,
            area_ha=8.0,
            crop_key='apple',
            growth_stage='mid_season',
            soil_key='silt_loam',
            timezone='Europe/Vienna',
            drip_emitter_spacing_m=0.4,
            drip_emitter_lph=2.2,
            drip_line_spacing_m=3.0,
            irrigation_efficiency=0.92,
            farmer_name='Markus Gruber',
            farmer_phone='+436601234567',
            farmer_chat_id='900000002',
            daily_alert_hour=19,
            active=True
        )
        orchard.rotate_invite_token(settings.INVITE_TOKEN_TTL_HOURS)
        session.add(orchard)
        session.commit()
        session.refresh(orchard)

        sensor2 = SensorModel(
            deveui='2CF7F1C044300002',
            name='Probe-Orchard-East (demo)',
            field_id=orchard.id,
            model_type='SenseCAP-Soil',
            install_depth_cm=50,
            battery_volts=3.68,
            last_moisture_pct=26.2,
            last_temp_c=19.5,
            last_seen=datetime.now(timezone.utc),
            last_measurement_at=datetime.now(timezone.utc),
            last_reading_source='simulation',
            is_simulated=True
        )
        session.add(sensor2)
        session.commit()

        logger.info('Database seeded with demo fields, probes and telemetry.')
