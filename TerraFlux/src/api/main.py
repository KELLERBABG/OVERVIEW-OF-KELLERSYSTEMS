"""FieldSense Irrigation — FastAPI Production Server & Dashboard API."""
import asyncio
import hashlib
import hmac
import uuid
import pathlib
from datetime import datetime, timezone, timedelta
from contextlib import asynccontextmanager
from typing import List, Dict, Any, Optional
from xml.sax.saxutils import escape as xml_escape
from zoneinfo import ZoneInfo
from fastapi import FastAPI, Depends, HTTPException, Query, Request, Response, Header, status
from fastapi.responses import HTMLResponse, PlainTextResponse
from fastapi.middleware.cors import CORSMiddleware
from sqlalchemy import delete as sa_delete
from sqlmodel import Session, select, text, func

from pydantic import BaseModel, Field as PydanticField
from fastapi.security import HTTPBearer, HTTPAuthorizationCredentials

from .database import create_db_and_tables, get_session, engine, LEGACY_ADMIN_PASSWORD
from .scheduler import DailyAdvisoryScheduler
from ..core.config import settings
from ..core.metrics import inc, mark_event, render_prometheus, snapshot as metrics_snapshot
from ..core.logger import logger
from ..core.security import hash_password, verify_password, create_access_token, decode_access_token
from ..core.rate_limit import auth_limiter, api_limiter, webhook_limiter
from ..core.models import (
    UserModel,
    FieldModel,
    SensorModel,
    TelemetryReadingModel,
    IrrigationEventModel,
    AdvisoryAlertModel,
    DispatchLogModel,
    ActuationEventModel,
    AuditLogModel,
)
from ..core.water_balance import WaterBalanceEngine, CROPS_CONFIG, SOILS_CONFIG
from ..core.advisor import (
    AgronomicAdvisor, assess_sensor_data, hours_since_reading,
    select_primary_sensor, usable_moisture,
)
from ..ingestion.weather import WeatherService
from ..ingestion.lorawan_decoder import LoRaWANDecoder
from ..bot.formatter import WhatsAppFormatter
from ..bot.handler import WhatsAppCommandHandler
from ..bot.dispatch import AdvisoryDispatcher
from ..bot.twilio_client import TwilioWhatsAppClient
from ..bot.i18n import normalize_language
from ..actuation import build_plan, execute_plan as execute_actuation_plan
from ..actuation import list_events as list_actuation_events
from ..actuation import record_event as record_actuation_event
from ..simulation.sensor_sim import SoilSensorSimulator
from ..simulation.bom_economics import BOMEconomicsModel

# Security & Auth Bearer Scheme
http_bearer = HTTPBearer(auto_error=False)

def client_key(request: Request) -> str:
    """Client identifier for rate limiting.

    X-Forwarded-For is only honoured when the TCP peer is a configured proxy.
    Otherwise any caller could rotate the header and bypass its own limit.
    """
    peer = request.client.host if request.client and request.client.host else 'unknown'
    forwarded = request.headers.get('x-forwarded-for')
    if forwarded and peer in settings.TRUSTED_PROXIES:
        return forwarded.split(',')[0].strip() or peer
    return peer


def telegram_deep_link(field: FieldModel) -> Optional[str]:
    return settings.telegram_deep_link(field.invite_token) if field.invite_token else None


def _validate_timezone(value: str) -> str:
    try:
        ZoneInfo(value)
    except Exception:
        raise HTTPException(status_code=400, detail=f"Unknown IANA timezone '{value}'")
    return value


def _mask_email(value: str) -> str:
    """Keep enough of an address for support, not enough for a log dump."""
    local, _, domain = (value or '').partition('@')
    if not domain:
        return '***'
    return f"{local[:2]}***@{domain}"


def _iso_utc(value: Optional[datetime]) -> Optional[str]:
    """Serialise a stored (usually naive UTC) timestamp with an explicit UTC offset."""
    if value is None:
        return None
    if value.tzinfo is None:
        value = value.replace(tzinfo=timezone.utc)
    return value.astimezone(timezone.utc).isoformat().replace('+00:00', 'Z')


def _validate_clock(value: Optional[str], label: str) -> Optional[str]:
    if value in (None, ''):
        return None
    parts = str(value).split(':')
    try:
        hour, minute = int(parts[0]), int(parts[1])
        if not (0 <= hour <= 23 and 0 <= minute <= 59):
            raise ValueError
    except (IndexError, ValueError):
        raise HTTPException(status_code=400, detail=f'{label} must be HH:MM')
    return f'{hour:02d}:{minute:02d}'

def validate_password_strength(password: str) -> Optional[str]:
    """Return an error message when the password does not meet the policy, else None."""
    if len(password or '') < settings.PASSWORD_MIN_LENGTH:
        return f'Password must be at least {settings.PASSWORD_MIN_LENGTH} characters long'
    if not any(c.isalpha() for c in password) or not any(c.isdigit() for c in password):
        return 'Password must contain at least one letter and one digit'
    return None

def enforce_rate_limit(limiter, key: str, limit: int, window_seconds: int, detail: str) -> None:
    """Raise HTTP 429 when the caller exceeded the limit."""
    allowed, retry_after = limiter.check(key, limit, window_seconds)
    if not allowed:
        logger.warning(f"[RATE LIMIT] {detail} | key={key} | retry_after={retry_after}s")
        raise HTTPException(
            status_code=status.HTTP_429_TOO_MANY_REQUESTS,
            detail=f'{detail}. Retry in {retry_after} seconds.',
            headers={'Retry-After': str(retry_after)}
        )

def get_current_user(
    request: Request,
    credentials: Optional[HTTPAuthorizationCredentials] = Depends(http_bearer),
    session: Session = Depends(get_session)
) -> UserModel:
    if not credentials:
        raise HTTPException(
            status_code=status.HTTP_401_UNAUTHORIZED,
            detail='Authentication credentials required',
            headers={'WWW-Authenticate': 'Bearer'}
        )
    token = credentials.credentials
    payload = decode_access_token(token)
    if not payload:
        raise HTTPException(
            status_code=status.HTTP_401_UNAUTHORIZED,
            detail='Invalid or expired authentication token',
            headers={'WWW-Authenticate': 'Bearer'}
        )
    user_id = payload.get('sub')
    user = session.get(UserModel, user_id)
    if not user or not user.is_active:
        raise HTTPException(
            status_code=status.HTTP_401_UNAUTHORIZED,
            detail='User not found or account is deactivated',
            headers={'WWW-Authenticate': 'Bearer'}
        )
    if int(payload.get('ver', 1)) != int(user.token_version):
        raise HTTPException(
            status_code=status.HTTP_401_UNAUTHORIZED,
            detail='Token has been revoked - please sign in again',
            headers={'WWW-Authenticate': 'Bearer'}
        )
    # A one-time/reset password can only be used to reach the endpoints needed to
    # replace it. Everything else stays locked until the password is changed.
    password_flow_paths = {
        '/api/v1/auth/password', '/api/v1/auth/me', '/api/v1/auth/logout'
    }
    if user.must_change_password and request.url.path not in password_flow_paths:
        raise HTTPException(
            status_code=status.HTTP_403_FORBIDDEN,
            detail='Password change required before using the API'
        )
    return user

def require_field_access(field: FieldModel, current_user: UserModel) -> None:
    """Enforce tenant isolation for field-scoped resources.

    Administrators may access every field; growers may only access fields they own.
    """
    if current_user.role == 'admin':
        return
    if field.user_id != current_user.id:
        raise HTTPException(
            status_code=status.HTTP_403_FORBIDDEN,
            detail='Permission denied to access this field'
        )

def validate_agronomy(crop_key: str, growth_stage: str, soil_key: str) -> None:
    """Reject unknown crops / growth stages / soils before they reach the agronomy engine."""
    if crop_key not in CROPS_CONFIG:
        raise HTTPException(
            status_code=400,
            detail=f"Unknown crop '{crop_key}'. Known crops: {', '.join(sorted(CROPS_CONFIG))}"
        )
    stages = CROPS_CONFIG[crop_key].get('stages', {})
    if growth_stage not in stages:
        raise HTTPException(
            status_code=400,
            detail=f"Unknown growth stage '{growth_stage}' for {crop_key}. Valid stages: {', '.join(sorted(stages))}"
        )
    if soil_key not in SOILS_CONFIG:
        raise HTTPException(
            status_code=400,
            detail=f"Unknown soil '{soil_key}'. Known soils: {', '.join(sorted(SOILS_CONFIG))}"
        )

def _sensor_payload(sensor: SensorModel) -> Dict[str, Any]:
    quality = assess_sensor_data(sensor)
    moisture = usable_moisture(sensor)
    return {
        'id': sensor.id,
        'deveui': sensor.deveui,
        'name': sensor.name,
        'field_id': sensor.field_id,
        'model_type': sensor.model_type,
        'install_depth_cm': sensor.install_depth_cm,
        'zone': sensor.zone,
        'valve_id': sensor.valve_id,
        # Only a usable reading is exposed as current. The raw value remains available
        # for diagnostics but must not drive the UI's moisture state.
        'last_moisture_pct': moisture,
        'raw_last_moisture_pct': sensor.last_moisture_pct,
        'data_quality': quality.quality,
        'last_temp_c': sensor.last_temp_c,
        'battery_volts': sensor.battery_volts,
        'last_seen': _iso_utc(sensor.last_seen) if sensor.last_seen else None,
        'last_measurement_at': (
            _iso_utc(sensor.last_measurement_at) if sensor.last_measurement_at else None
        ),
        'has_data': moisture is not None,
        'last_reading_source': sensor.last_reading_source,
        'is_simulated': sensor.is_simulated,
        'profile': {
            'moisture_15cm_pct': sensor.moisture_15cm_pct,
            'moisture_30cm_pct': sensor.moisture_30cm_pct,
            'moisture_60cm_pct': sensor.moisture_60cm_pct,
            'soil_ec_us_cm': sensor.soil_ec_us_cm,
            'deep_percolation': sensor.deep_percolation
        }
    }

def _zone_payload(field: FieldModel, sensors: List[SensorModel]) -> List[Dict[str, Any]]:
    """Per-zone soil status derived from every probe that represents each zone.

    Previously a dict keyed by zone silently kept only the last probe, so a second
    probe in the same zone disappeared from the dashboard. Probes are now aggregated:
    the zone moisture is the mean of the probes that reported, and the status is taken
    from the driest one (the one that would trigger irrigation).
    """
    grouped: Dict[str, List[SensorModel]] = {}
    for sensor in sensors:
        grouped.setdefault(sensor.zone or 'BLOCK', []).append(sensor)

    zones: List[Dict[str, Any]] = []
    for key in sorted(grouped):
        probes = grouped[key]
        # Aggregate only readings that may be shown: a fresh heartbeat from one probe
        # must not make a stale probe's moisture current, and stale values are omitted.
        usable = {p.id: usable_moisture(p) for p in probes}
        with_data = [p for p in probes if usable[p.id] is not None]
        moisture = (sum(usable[p.id] for p in with_data) / len(with_data)) if with_data else None
        worst = min(with_data, key=lambda p: usable[p.id]) if with_data else probes[0]
        status = WaterBalanceEngine.analyze_soil_status(
            current_moisture_pct=moisture,
            crop_key=field.crop_key,
            growth_stage=field.growth_stage,
            soil_key=field.soil_key
        )
        measurements = [p.last_measurement_at for p in probes if p.last_measurement_at]
        newest_measurement = max(
            measurements,
            key=lambda value: value.replace(tzinfo=timezone.utc) if value.tzinfo is None else value
        ) if measurements else None
        seen = [p.last_seen for p in probes if p.last_seen]
        newest = max(seen, key=lambda value: value.replace(tzinfo=timezone.utc) if value.tzinfo is None else value) if seen else None
        battery = next((p.battery_volts for p in probes if p.battery_volts is not None), None)
        zones.append({
            'zone': key,
            'sensor_id': worst.id,
            'sensor_name': worst.name,
            'probe_ids': [p.id for p in probes],
            'probe_count': len(probes),
            'moisture_pct': round(moisture, 1) if moisture is not None else None,
            'temperature_c': worst.last_temp_c,
            'battery_volts': battery,
            'threshold_pct': status.threshold_moisture_pct,
            'is_stressed': status.is_stressed if with_data else False,
            'has_data': bool(with_data),
            # Liveness is deliberately named separately from measurement freshness.
            'last_contact_at': _iso_utc(newest) if newest else None,
            'last_measurement_at': (
                _iso_utc(newest_measurement) if newest_measurement else None
            ),
            'profile': {
                'moisture_15cm_pct': worst.moisture_15cm_pct,
                'moisture_30cm_pct': worst.moisture_30cm_pct,
                'moisture_60cm_pct': worst.moisture_60cm_pct,
                'soil_ec_us_cm': worst.soil_ec_us_cm,
                'deep_percolation': worst.deep_percolation
            }
        })
    return zones

class RegisterRequest(BaseModel):
    """Self-serve grower registration payload.

    NOTE: the role is deliberately NOT client-controllable. Public registration always
    creates a 'grower' account; elevation to 'admin' requires an authenticated
    administrator calling POST /api/v1/admin/users/{user_id}/role.
    """
    email: str
    password: str
    full_name: Optional[str] = 'Grower'

class RoleUpdateRequest(BaseModel):
    """Administrative role assignment payload (admin-only endpoint)."""
    role: str

class FieldCreateRequest(BaseModel):
    """Payload for creating a new farm block."""
    name: str = PydanticField(min_length=1, max_length=200)
    location_name: Optional[str] = PydanticField(default=None, max_length=300)
    latitude: Optional[float] = PydanticField(default=None, ge=-90, le=90)
    longitude: Optional[float] = PydanticField(default=None, ge=-180, le=180)
    area_ha: float = PydanticField(default=1.0, gt=0, le=10000)
    crop_key: str = 'grapevine'
    growth_stage: str = 'mid_season'
    soil_key: str = 'sandy_loam'
    timezone: str = 'Europe/Berlin'
    daily_alert_hour: int = PydanticField(default=19, ge=0, le=23)
    drip_emitter_spacing_m: float = PydanticField(default=0.5, gt=0, le=10)
    drip_emitter_lph: float = PydanticField(default=2.0, gt=0, le=100)
    drip_line_spacing_m: float = PydanticField(default=2.0, gt=0, le=20)
    irrigation_efficiency: float = PydanticField(default=0.90, ge=0.1, le=1.0)
    farmer_name: Optional[str] = PydanticField(default=None, max_length=200)
    farmer_phone: Optional[str] = PydanticField(default=None, max_length=32)
    farmer_chat_id: Optional[str] = PydanticField(default=None, max_length=64)
    language: str = 'en'
    quiet_hours_start: Optional[str] = None
    quiet_hours_end: Optional[str] = None
    digest_enabled: bool = False
    digest_day: int = PydanticField(default=0, ge=0, le=6)
    digest_hour: int = PydanticField(default=8, ge=0, le=23)
    escalation_phone: Optional[str] = PydanticField(default=None, max_length=32)
    user_id: Optional[int] = None  # administrators may create a block for another tenant

class FieldUpdateRequest(BaseModel):
    """Partial update of a farm block - every field is optional."""
    name: Optional[str] = PydanticField(default=None, min_length=1, max_length=200)
    location_name: Optional[str] = PydanticField(default=None, max_length=300)
    latitude: Optional[float] = PydanticField(default=None, ge=-90, le=90)
    longitude: Optional[float] = PydanticField(default=None, ge=-180, le=180)
    area_ha: Optional[float] = PydanticField(default=None, gt=0, le=10000)
    crop_key: Optional[str] = None
    growth_stage: Optional[str] = None
    soil_key: Optional[str] = None
    timezone: Optional[str] = None
    daily_alert_hour: Optional[int] = PydanticField(default=None, ge=0, le=23)
    drip_emitter_spacing_m: Optional[float] = PydanticField(default=None, gt=0, le=10)
    drip_emitter_lph: Optional[float] = PydanticField(default=None, gt=0, le=100)
    drip_line_spacing_m: Optional[float] = PydanticField(default=None, gt=0, le=20)
    irrigation_efficiency: Optional[float] = PydanticField(default=None, ge=0.1, le=1.0)
    farmer_name: Optional[str] = PydanticField(default=None, max_length=200)
    farmer_phone: Optional[str] = PydanticField(default=None, max_length=32)
    farmer_chat_id: Optional[str] = PydanticField(default=None, max_length=64)
    language: Optional[str] = None
    quiet_hours_start: Optional[str] = None
    quiet_hours_end: Optional[str] = None
    digest_enabled: Optional[bool] = None
    digest_day: Optional[int] = PydanticField(default=None, ge=0, le=6)
    digest_hour: Optional[int] = PydanticField(default=None, ge=0, le=23)
    escalation_phone: Optional[str] = PydanticField(default=None, max_length=32)
    active: Optional[bool] = None
    paused_until: Optional[datetime] = None

class SensorCreateRequest(BaseModel):
    """Payload for registering a soil probe against a farm block."""
    deveui: str
    name: Optional[str] = None
    model_type: str = 'Dragino-LSE01'
    install_depth_cm: int = 40
    zone: Optional[str] = None
    valve_id: Optional[str] = None
    is_simulated: bool = False

class SensorUpdateRequest(BaseModel):
    """Partial update of a soil probe."""
    name: Optional[str] = None
    model_type: Optional[str] = None
    install_depth_cm: Optional[int] = None
    zone: Optional[str] = None
    valve_id: Optional[str] = None
    is_simulated: Optional[bool] = None
    field_id: Optional[int] = None

class SensorBindRequest(BaseModel):
    """Bind an existing (possibly orphaned) probe to a farm block."""
    field_id: int
    zone: Optional[str] = None

class LoginRequest(BaseModel):
    email: str
    password: str

class PasswordChangeRequest(BaseModel):
    current_password: str
    new_password: str

class PasswordResetRequest(BaseModel):
    new_password: str

class AccountDeleteRequest(BaseModel):
    password: str

class SimulatorMessageRequest(BaseModel):
    field_id: int
    text: str = PydanticField(min_length=1, max_length=500)

class AuthTokenResponse(BaseModel):
    access_token: str
    token_type: str = 'bearer'
    user_id: int
    email: str
    role: str
    full_name: str
    must_change_password: bool = False

@asynccontextmanager
async def lifespan(app: FastAPI):
    # Fail fast on insecure or non-functional production configuration instead of
    # silently shipping a demo secret, an unusable admin account or no delivery path.
    if settings.is_production:
        if not settings.SECRET_KEY or settings.SECRET_KEY == 'fieldsense-dev-insecure-secret-key-change-me':
            raise RuntimeError('SECRET_KEY must be set to a unique value when ENVIRONMENT=production')
        if (
            not settings.ADMIN_PASSWORD
            or len(settings.ADMIN_PASSWORD) < 12
            or settings.ADMIN_PASSWORD == LEGACY_ADMIN_PASSWORD
        ):
            raise RuntimeError(
                'ADMIN_PASSWORD must be set to at least 12 characters and must not be the '
                'retired published password when ENVIRONMENT=production'
            )
        if settings.TELEGRAM_BOT_TOKEN and not settings.TELEGRAM_BOT_USERNAME:
            raise RuntimeError(
                'TELEGRAM_BOT_USERNAME must be set when TELEGRAM_BOT_TOKEN is configured, '
                'otherwise invite deep links silently disappear'
            )
        if not settings.TTN_WEBHOOK_SECRET:
            raise RuntimeError('TTN_WEBHOOK_SECRET must be set when ENVIRONMENT=production')
        if settings.ALLOW_UNVERIFIED_WEBHOOKS:
            raise RuntimeError('ALLOW_UNVERIFIED_WEBHOOKS must not be enabled in production')
        if not settings.delivery_channel_configured:
            raise RuntimeError(
                'No delivery channel is configured. Set TELEGRAM_BOT_TOKEN or Twilio '
                'credentials: an advisory that cannot be delivered is not an advisory.'
            )
    logger.info("[STARTUP] Initializing FieldSense database and background services...")
    create_db_and_tables()
    with Session(engine) as session:
        from ..core.models import UserModel
        admins = session.exec(
            select(UserModel).where(UserModel.role == 'admin').where(UserModel.is_active)
        ).all()
    if not admins:
        raise RuntimeError(
            'No active administrator exists. Set ADMIN_EMAIL and ADMIN_PASSWORD for the first boot.'
        )
    mark_event('startup')
    await DailyAdvisoryScheduler.start()
    yield
    logger.info("[SHUTDOWN] Stopping background services...")
    await DailyAdvisoryScheduler.stop()

app = FastAPI(
    title='TerraFlux Platform (FieldSense Engine)',
    description='Autonomous IoT Viticulture & WhatsApp Advisory Platform with Physical Soil Balance & BOM Feasibility Engine',
    version='1.0.0',
    lifespan=lifespan
)

# CORS Policy
app.add_middleware(
    CORSMiddleware,
    allow_origins=settings.CORS_ORIGINS,
    allow_credentials=False if '*' in settings.CORS_ORIGINS else True,
    allow_methods=['GET', 'POST', 'OPTIONS'],
    allow_headers=['*']
)

# Request ID and Tracing Middleware
@app.middleware('http')
async def request_id_and_logging_middleware(request: Request, call_next):
    request_id = request.headers.get('X-Request-ID', str(uuid.uuid4()))
    request.state.request_id = request_id
    
    start_time = datetime.now(timezone.utc)
    response: Response = await call_next(request)
    duration_ms = round((datetime.now(timezone.utc) - start_time).total_seconds() * 1000, 2)
    
    response.headers['X-Request-ID'] = request_id
    response.headers['X-Content-Type-Options'] = 'nosniff'
    response.headers['X-Frame-Options'] = 'SAMEORIGIN'
    response.headers['Referrer-Policy'] = 'strict-origin-when-cross-origin'
    response.headers['Content-Security-Policy'] = (
        "default-src 'self'; "
        "script-src 'self' 'unsafe-inline' https://cdn.tailwindcss.com https://cdn.jsdelivr.net https://cdnjs.cloudflare.com; "
        "style-src 'self' 'unsafe-inline' https://cdn.jsdelivr.net https://cdnjs.cloudflare.com https://fonts.googleapis.com; "
        "font-src 'self' data: https://fonts.gstatic.com https://cdnjs.cloudflare.com; "
        "img-src 'self' data: https:; connect-src 'self'"
    )
    logger.info(f"[{request.method}] {request.url.path} -> {response.status_code} ({duration_ms}ms) | req_id={request_id}")
    return response

# ==========================================
# 1. Health, Readiness & Liveness Probes
# ==========================================

@app.get('/healthz')
@app.get('/api/v1/health')
def liveness_check(session: Session = Depends(get_session)):
    """Liveness probe with the two operational signals that matter for this product.

    Delivery: is a channel configured at all? Freshness: how many probes have gone
    silent? Neither answer requires SQL access from the operator.
    """
    metrics = metrics_snapshot()
    stale_probes = 0
    try:
        cutoff = datetime.now(timezone.utc).replace(tzinfo=None) - timedelta(
            hours=settings.MAX_READING_AGE_HOURS
        )
        reading_at = func.coalesce(SensorModel.last_measurement_at, SensorModel.last_seen)
        stale_probes = len(session.exec(
            select(SensorModel)
            .where(SensorModel.last_moisture_pct.is_not(None))
            .where(reading_at.is_(None) | (reading_at < cutoff))
        ).all())
    except Exception:
        stale_probes = -1
    return {
        'status': 'healthy',
        'service': 'FieldSense Irrigation',
        'environment': settings.ENVIRONMENT,
        'delivery_configured': settings.delivery_channel_configured,
        'stale_probes': stale_probes,
        'last_advisory_at': metrics['last_events'].get('last_advisory_at'),
        'last_dispatch_attempt_at': metrics['last_events'].get('last_dispatch_attempt_at'),
        'timestamp': datetime.now(timezone.utc).isoformat(),
    }

@app.get('/readyz')
def readiness_check(session: Session = Depends(get_session)):
    """Readiness probe: verifies database connectivity and core services."""
    try:
        session.exec(text('SELECT 1')).first()
        return {
            'status': 'ready',
            'database': 'connected',
            'delivery_configured': settings.delivery_channel_configured,
            'timestamp': datetime.now(timezone.utc).isoformat(),
        }
    except Exception as e:
        logger.error(f"[READINESS FAILED] Database connectivity error: {e}")
        raise HTTPException(status_code=status.HTTP_503_SERVICE_UNAVAILABLE, detail='Database unavailable')

@app.get('/metrics')
def metrics_endpoint(
    authorization: Optional[str] = Header(default=None),
    x_metrics_token: Optional[str] = Header(default=None, alias='X-Metrics-Token'),
):
    """Prometheus text metrics. Protected when METRICS_TOKEN is configured."""
    if settings.METRICS_TOKEN:
        supplied = x_metrics_token or (
            authorization.replace('Bearer ', '') if authorization else None
        )
        if supplied != settings.METRICS_TOKEN:
            raise HTTPException(status_code=status.HTTP_401_UNAUTHORIZED, detail='Invalid metrics token')
    return PlainTextResponse(render_prometheus(), media_type='text/plain; version=0.0.4')

# ==========================================
# 1b. Multi-Tenant Authentication & Accounts
# ==========================================

@app.post('/api/v1/auth/register', response_model=AuthTokenResponse)
def register_user(payload: RegisterRequest, request: Request, session: Session = Depends(get_session)):
    """Self-serve registration for farm owners and agronomists."""
    enforce_rate_limit(
        auth_limiter,
        f'register:{client_key(request)}',
        settings.REGISTER_RATE_LIMIT_PER_HOUR,
        3600,
        'Too many registration attempts'
    )
    clean_email = payload.email.strip().lower()
    if not clean_email or '@' not in clean_email:
        raise HTTPException(status_code=400, detail='Valid email address is required')
    password_error = validate_password_strength(payload.password)
    if password_error:
        raise HTTPException(status_code=400, detail=password_error)

    existing = session.exec(select(UserModel).where(UserModel.email == clean_email)).first()
    if existing:
        raise HTTPException(status_code=400, detail='A user with this email is already registered')

    user = UserModel(
        email=clean_email,
        hashed_password=hash_password(payload.password),
        full_name=payload.full_name or 'Grower',
        # Public registration can never create an administrator (privilege escalation guard).
        role='grower',
        is_active=True
    )
    session.add(user)
    session.commit()
    session.refresh(user)

    token = create_access_token(
        user_id=user.id, email=user.email, role=user.role, token_version=user.token_version
    )
    return AuthTokenResponse(
        access_token=token,
        token_type='bearer',
        user_id=user.id,
        email=user.email,
        role=user.role,
        full_name=user.full_name,
        must_change_password=bool(user.must_change_password),
    )

@app.post('/api/v1/auth/login', response_model=AuthTokenResponse)
def login_user(payload: LoginRequest, request: Request, session: Session = Depends(get_session)):
    """Authenticate with email and password to receive signed JWT-style bearer token."""
    enforce_rate_limit(
        auth_limiter,
        f'login-ip:{client_key(request)}',
        settings.LOGIN_RATE_LIMIT_PER_MINUTE,
        60,
        'Too many login attempts from this address'
    )

    clean_email = payload.email.strip().lower()
    lock_key = f'login-user:{clean_email}'
    locked, remaining = auth_limiter.is_locked(lock_key)
    if locked:
        logger.warning(f"[SECURITY] Login attempt for locked account '{_mask_email(clean_email)}'")
        raise HTTPException(
            status_code=status.HTTP_429_TOO_MANY_REQUESTS,
            detail=f'Too many failed attempts. Account locked for {remaining} seconds.',
            headers={'Retry-After': str(remaining)}
        )

    user = session.exec(select(UserModel).where(UserModel.email == clean_email)).first()
    if not user or not verify_password(payload.password, user.hashed_password):
        # Count the failure for unknown accounts too, so the endpoint cannot be used
        # to enumerate registered email addresses.
        just_locked = auth_limiter.register_failure(
            lock_key, settings.LOGIN_MAX_FAILURES, settings.LOGIN_LOCK_SECONDS
        )
        if just_locked:
            logger.warning(f"[SECURITY] Account '{_mask_email(clean_email)}' locked after repeated failed logins")
            raise HTTPException(
                status_code=status.HTTP_429_TOO_MANY_REQUESTS,
                detail=f'Too many failed attempts. Account locked for {settings.LOGIN_LOCK_SECONDS} seconds.',
                headers={'Retry-After': str(settings.LOGIN_LOCK_SECONDS)}
            )
        raise HTTPException(status_code=status.HTTP_401_UNAUTHORIZED, detail='Invalid email or password')
    if not user.is_active:
        raise HTTPException(status_code=status.HTTP_403_FORBIDDEN, detail='User account is deactivated')

    auth_limiter.reset(lock_key)
    user.last_login_at = datetime.now(timezone.utc)
    session.add(user)
    session.commit()
    session.refresh(user)
    token = create_access_token(
        user_id=user.id, email=user.email, role=user.role, token_version=user.token_version
    )
    return AuthTokenResponse(
        access_token=token,
        token_type='bearer',
        user_id=user.id,
        email=user.email,
        role=user.role,
        full_name=user.full_name,
        must_change_password=bool(user.must_change_password),
    )

@app.post('/api/v1/auth/logout')
def logout_user(
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Revoke every token issued for the current user (server-side logout)."""
    current_user.token_version = int(current_user.token_version) + 1
    session.add(current_user)
    session.commit()
    logger.info(f"[AUTH] Tokens revoked for user {current_user.id} (logout)")
    return {'status': 'logged_out', 'revoked_tokens': True}

@app.post('/api/v1/auth/password', response_model=AuthTokenResponse)
def change_password(
    payload: PasswordChangeRequest,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Change the signed-in user's password and revoke every previous token."""
    if not verify_password(payload.current_password, current_user.hashed_password):
        logger.warning(f"[AUTH] Rejected password change for user {current_user.id}: wrong current password")
        raise HTTPException(status_code=400, detail='Current password is incorrect')
    password_error = validate_password_strength(payload.new_password)
    if password_error:
        raise HTTPException(status_code=400, detail=password_error)
    if payload.new_password == payload.current_password:
        raise HTTPException(status_code=400, detail='New password must differ from the current password')

    current_user.hashed_password = hash_password(payload.new_password)
    current_user.must_change_password = False
    current_user.token_version = int(current_user.token_version) + 1
    session.add(current_user)
    session.add(AuditLogModel(action='password_changed', actor=current_user.email))
    session.commit()
    session.refresh(current_user)
    logger.info(f"[AUTH] Password changed for user {current_user.id}; all previous tokens revoked")

    token = create_access_token(
        user_id=current_user.id, email=current_user.email,
        role=current_user.role, token_version=current_user.token_version,
        expires_in_hours=settings.ACCESS_TOKEN_HOURS,
    )
    return AuthTokenResponse(
        access_token=token, token_type='bearer', user_id=current_user.id,
        email=current_user.email, role=current_user.role,
        full_name=current_user.full_name, must_change_password=False,
    )

@app.get('/api/v1/auth/me')
def get_current_user_profile(
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Retrieve profile and list of owned farm fields for authenticated user."""
    user_fields = session.exec(select(FieldModel).where(FieldModel.user_id == current_user.id)).all()
    return {
        'id': current_user.id,
        'email': current_user.email,
        'full_name': current_user.full_name,
        'role': current_user.role,
        'is_active': current_user.is_active,
        'created_at': _iso_utc(current_user.created_at),
        'fields_count': len(user_fields),
        'must_change_password': bool(current_user.must_change_password),
        'fields': [
            {
                'id': f.id,
                'name': f.name,
                'location': f.location_name,
                'crop_key': f.crop_key,
                'area_ha': f.area_ha,
                'farmer_chat_id': f.farmer_chat_id,
                'invite_token': f.invite_token,
                'telegram_deep_link': telegram_deep_link(f),
            }
            for f in user_fields
        ]
    }

@app.post('/api/v1/admin/users/{user_id}/role')
def set_user_role(
    user_id: int,
    payload: RoleUpdateRequest,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Promote or demote a user account. Administrator-only.

    Replaces the previous behaviour where a self-registering client could simply
    pass {"role": "admin"} and receive administrator privileges.
    """
    if current_user.role != 'admin':
        raise HTTPException(
            status_code=status.HTTP_403_FORBIDDEN,
            detail='Administrator role required to manage user roles'
        )

    target = session.get(UserModel, user_id)
    if not target:
        raise HTTPException(status_code=404, detail='User not found')

    new_role = payload.role.strip().lower()
    if new_role not in ('admin', 'grower'):
        raise HTTPException(status_code=400, detail="Role must be 'admin' or 'grower'")

    if target.id == current_user.id and new_role != 'admin':
        raise HTTPException(
            status_code=400,
            detail='Cannot demote your own administrator account'
        )

    target.role = new_role
    session.add(target)
    session.add(AuditLogModel(
        action='role_changed', actor=current_user.email,
        detail=f'user {target.id} -> {new_role}'
    ))
    session.commit()
    session.refresh(target)
    logger.info(f"[AUTH] Role for user {target.id} set to '{new_role}' by admin {current_user.id}")
    return {'user_id': target.id, 'email': target.email, 'role': target.role, 'is_active': target.is_active}

@app.get('/api/v1/admin/users')
def list_users(
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """List accounts for user administration. Administrator-only."""
    if current_user.role != 'admin':
        raise HTTPException(status_code=403, detail='Administrator role required')
    users = session.exec(select(UserModel).order_by(UserModel.id)).all()
    return [
        {
            'id': u.id, 'email': u.email, 'full_name': u.full_name, 'role': u.role,
            'is_active': u.is_active, 'must_change_password': bool(u.must_change_password),
            'last_login_at': _iso_utc(u.last_login_at) if u.last_login_at else None,
            'created_at': _iso_utc(u.created_at) if u.created_at else None,
        }
        for u in users
    ]

@app.post('/api/v1/admin/users/{user_id}/deactivate')
def deactivate_user(
    user_id: int,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Deactivate an account and revoke its tokens. Administrator-only."""
    if current_user.role != 'admin':
        raise HTTPException(status_code=403, detail='Administrator role required')
    target = session.get(UserModel, user_id)
    if not target:
        raise HTTPException(status_code=404, detail='User not found')
    if target.id == current_user.id:
        raise HTTPException(status_code=400, detail='Cannot deactivate your own account')
    target.is_active = False
    target.token_version = int(target.token_version) + 1
    session.add(target)
    session.add(AuditLogModel(action='user_deactivated', actor=current_user.email, detail=f'user {target.id}'))
    session.commit()
    return {'user_id': target.id, 'email': target.email, 'is_active': target.is_active}

@app.post('/api/v1/admin/users/{user_id}/reset-password')
def admin_reset_password(
    user_id: int,
    payload: PasswordResetRequest,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Set a temporary password for another account and revoke its tokens.

    Self-serve email reset needs an email provider; until then an administrator
    performs the reset out of band and the user is forced to change it at login.
    """
    if current_user.role != 'admin':
        raise HTTPException(status_code=403, detail='Administrator role required')
    target = session.get(UserModel, user_id)
    if not target:
        raise HTTPException(status_code=404, detail='User not found')
    password_error = validate_password_strength(payload.new_password)
    if password_error:
        raise HTTPException(status_code=400, detail=password_error)
    target.hashed_password = hash_password(payload.new_password)
    target.must_change_password = True
    target.token_version = int(target.token_version) + 1
    session.add(target)
    session.add(AuditLogModel(action='password_reset', actor=current_user.email, detail=f'user {target.id}'))
    session.commit()
    logger.info(f"[AUTH] Password reset for user {target.id} by admin {current_user.id}")
    return {'user_id': target.id, 'email': target.email, 'must_change_password': True}

@app.get('/api/v1/admin/audit-logs')
def list_audit_logs(
    limit: int = Query(default=100, ge=1, le=500),
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Security-relevant audit trail. Administrator-only."""
    if current_user.role != 'admin':
        raise HTTPException(status_code=403, detail='Administrator role required')
    entries = session.exec(
        select(AuditLogModel).order_by(AuditLogModel.created_at.desc()).limit(limit)
    ).all()
    return [
        {
            'id': e.id, 'action': e.action, 'actor': e.actor,
            'field_id': e.field_id, 'detail': e.detail,
            'created_at': _iso_utc(e.created_at) if e.created_at else None,
        }
        for e in entries
    ]

# ==========================================
# 2. Core REST Endpoints: Fields & Telemetry
# ==========================================

@app.get('/api/v1/fields')
def list_fields(
    limit: int = Query(default=20, ge=1, le=100),
    offset: int = Query(default=0, ge=0),
    include_inactive: bool = Query(default=False, description='Also list deactivated blocks'),
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """List registered fields with pagination, multi-tenant isolation, and soil status.

    Requires authentication. Growers only see the fields they own; administrators see
    all fields. Contact details and Telegram invite tokens are only disclosed to the
    owner of a field (or an administrator).
    """
    statement = select(FieldModel)
    if current_user.role != 'admin':
        statement = statement.where(FieldModel.user_id == current_user.id)
    if not include_inactive:
        statement = statement.where(FieldModel.active == True)  # noqa: E712 (SQLAlchemy column truthiness)
    statement = statement.offset(offset).limit(limit)
    enforce_rate_limit(
        api_limiter, f'api:{current_user.id}', settings.API_RATE_LIMIT_PER_MINUTE, 60,
        'API rate limit exceeded'
    )
    fields = session.exec(statement).all()
    results = []
    
    for f in fields:
        sensors = session.exec(select(SensorModel).where(SensorModel.field_id == f.id)).all()
        sensor = select_primary_sensor(sensors)
        data = assess_sensor_data(sensor)
        moisture = usable_moisture(sensor)
        status = WaterBalanceEngine.analyze_soil_status(
            current_moisture_pct=moisture,
            crop_key=f.crop_key,
            growth_stage=f.growth_stage,
            soil_key=f.soil_key
        )
        may_see_contact = (current_user.role == 'admin') or (f.user_id == current_user.id)
        results.append({
            'id': f.id,
            'name': f.name,
            'location': f.location_name,
            'latitude': f.latitude,
            'longitude': f.longitude,
            'area_ha': f.area_ha,
            'crop_key': f.crop_key,
            'growth_stage': f.growth_stage,
            'soil_key': f.soil_key,
            'timezone': f.timezone or 'Europe/Berlin',
            'daily_alert_hour': f.daily_alert_hour,
            'application_rate_mm_h': round(f.application_rate_mm_h, 2),
            'farmer_name': f.farmer_name if may_see_contact else None,
            'farmer_phone': f.farmer_phone if may_see_contact else None,
            'farmer_chat_id': f.farmer_chat_id if may_see_contact else None,
            'invite_token': f.invite_token if may_see_contact else None,
            'invite_token_expires_at': (
                _iso_utc(f.invite_token_expires_at) if may_see_contact and f.invite_token_expires_at else None
            ),
            'telegram_deep_link': telegram_deep_link(f) if may_see_contact else None,
            'probe_count': len(sensors),
            'data_quality': data.quality,
            'data_age_hours': round(data.age_hours, 1) if data.has_data else None,
            'sensor': {
                **_sensor_payload(sensor),
                'data_age_hours': round(data.age_hours, 1) if data.has_data else None,
            } if sensor else None,
            'soil_status': {
                'field_capacity_pct': status.field_capacity_pct,
                'wilting_point_pct': status.wilting_point_pct,
                'saturation_pct': status.saturation_pct,
                'raw_mm': status.raw_mm,
                'taw_mm': status.taw_mm,
                'threshold_moisture_pct': status.threshold_moisture_pct,
                'current_moisture_pct': status.current_moisture_pct,
                'depletion_mm': status.depletion_mm,
                'stress_index': status.stress_index,
                'is_stressed': status.is_stressed
            }
        })
    return results

@app.post('/api/v1/fields/{field_id}/invite-token')
def refresh_field_invite_token(
    field_id: int,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Regenerate private Telegram onboarding invite token for a farm field."""
    field = session.get(FieldModel, field_id)
    if not field:
        raise HTTPException(status_code=404, detail='Field not found')
    if current_user.role != 'admin' and field.user_id != current_user.id:
        raise HTTPException(status_code=403, detail='Permission denied to manage this field')

    field.rotate_invite_token(settings.INVITE_TOKEN_TTL_HOURS)
    session.add(field)
    session.commit()
    session.refresh(field)
    logger.info(f"[ONBOARDING] New invite token issued for field {field.id} by user {current_user.id}")

    return {
        'field_id': field.id,
        'field_name': field.name,
        'invite_token': field.invite_token,
        'invite_token_expires_at': (
            _iso_utc(field.invite_token_expires_at) if field.invite_token_expires_at else None
        ),
        'telegram_deep_link': telegram_deep_link(field),
    }

@app.post('/api/v1/fields', status_code=status.HTTP_201_CREATED)
def create_field(
    payload: FieldCreateRequest,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Create a new farm block owned by the caller (administrators may assign an owner)."""
    enforce_rate_limit(
        api_limiter, f'api:{current_user.id}', settings.API_RATE_LIMIT_PER_MINUTE, 60,
        'API rate limit exceeded'
    )
    if not payload.name.strip():
        raise HTTPException(status_code=400, detail='Field name is required')
    validate_agronomy(payload.crop_key, payload.growth_stage, payload.soil_key)
    timezone_value = _validate_timezone(payload.timezone)
    quiet_start = _validate_clock(payload.quiet_hours_start, 'quiet_hours_start')
    quiet_end = _validate_clock(payload.quiet_hours_end, 'quiet_hours_end')
    if bool(quiet_start) != bool(quiet_end):
        raise HTTPException(status_code=400, detail='quiet_hours_start and quiet_hours_end must be set together')

    owner_id = current_user.id
    if payload.user_id is not None:
        if current_user.role != 'admin':
            raise HTTPException(status_code=403, detail='Only administrators may assign another owner')
        owner_id = payload.user_id

    field = FieldModel(
        user_id=owner_id,
        name=payload.name.strip(),
        location_name=payload.location_name or 'Unspecified',
        latitude=payload.latitude if payload.latitude is not None else 48.0833,
        longitude=payload.longitude if payload.longitude is not None else 7.6833,
        area_ha=payload.area_ha,
        crop_key=payload.crop_key,
        growth_stage=payload.growth_stage,
        soil_key=payload.soil_key,
        timezone=timezone_value,
        daily_alert_hour=payload.daily_alert_hour,
        drip_emitter_spacing_m=payload.drip_emitter_spacing_m,
        drip_emitter_lph=payload.drip_emitter_lph,
        drip_line_spacing_m=payload.drip_line_spacing_m,
        irrigation_efficiency=payload.irrigation_efficiency,
        farmer_name=payload.farmer_name or current_user.full_name,
        farmer_phone=payload.farmer_phone or '',
        farmer_chat_id=payload.farmer_chat_id,
        language=normalize_language(payload.language),
        quiet_hours_start=quiet_start,
        quiet_hours_end=quiet_end,
        digest_enabled=payload.digest_enabled,
        digest_day=payload.digest_day,
        digest_hour=payload.digest_hour,
        escalation_phone=payload.escalation_phone,
        active=True
    )
    field.rotate_invite_token(settings.INVITE_TOKEN_TTL_HOURS)
    session.add(field)
    session.commit()
    session.refresh(field)
    logger.info(f"[FIELD CREATED] '{field.name}' (id={field.id}) by user {current_user.id}")
    return {
        'id': field.id,
        'name': field.name,
        'location': field.location_name,
        'area_ha': field.area_ha,
        'crop_key': field.crop_key,
        'growth_stage': field.growth_stage,
        'soil_key': field.soil_key,
        'timezone': field.timezone,
        'daily_alert_hour': field.daily_alert_hour,
        'invite_token': field.invite_token,
        'invite_token_expires_at': (
            _iso_utc(field.invite_token_expires_at) if field.invite_token_expires_at else None
        ),
        'telegram_deep_link': telegram_deep_link(field),
    }

@app.get('/api/v1/fields/{field_id}')
def get_field(
    field_id: int,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Full detail of one farm block: sensors, per-zone status and configuration."""
    field = session.get(FieldModel, field_id)
    if not field:
        raise HTTPException(status_code=404, detail='Field not found')
    require_field_access(field, current_user)

    sensors = session.exec(select(SensorModel).where(SensorModel.field_id == field.id)).all()
    sensor = select_primary_sensor(sensors)
    data = assess_sensor_data(sensor)
    moisture = usable_moisture(sensor)
    status = WaterBalanceEngine.analyze_soil_status(
        current_moisture_pct=moisture,
        crop_key=field.crop_key,
        growth_stage=field.growth_stage,
        soil_key=field.soil_key
    )
    return {
        'id': field.id,
        'name': field.name,
        'location': field.location_name,
        'latitude': field.latitude,
        'longitude': field.longitude,
        'area_ha': field.area_ha,
        'crop_key': field.crop_key,
        'growth_stage': field.growth_stage,
        'soil_key': field.soil_key,
        'timezone': field.timezone,
        'daily_alert_hour': field.daily_alert_hour,
        'active': field.active,
        'paused_until': _iso_utc(field.paused_until) if field.paused_until else None,
        'application_rate_mm_h': round(field.application_rate_mm_h, 2),
        'gross_application_rate_mm_h': round(field.gross_application_rate_mm_h, 2),
        'irrigation_efficiency': field.irrigation_efficiency,
        'farmer_name': field.farmer_name,
        'farmer_phone': field.farmer_phone,
        'farmer_chat_id': field.farmer_chat_id,
        'invite_token': field.invite_token,
        'invite_token_expires_at': (
            _iso_utc(field.invite_token_expires_at) if field.invite_token_expires_at else None
        ),
        'telegram_deep_link': telegram_deep_link(field),
        'probe_count': len(sensors),
        'data_quality': data.quality,
        'data_age_hours': round(data.age_hours, 1) if data.has_data else None,
        'data_reason': data.reason or None,
        'soil_status': {
            'field_capacity_pct': status.field_capacity_pct,
            'wilting_point_pct': status.wilting_point_pct,
            'saturation_pct': status.saturation_pct,
            'raw_mm': status.raw_mm,
            'taw_mm': status.taw_mm,
            'threshold_moisture_pct': status.threshold_moisture_pct,
            'current_moisture_pct': status.current_moisture_pct,
            'depletion_mm': status.depletion_mm,
            'stress_index': status.stress_index,
            'is_stressed': status.is_stressed
        },
        'sensor': _sensor_payload(sensor) if sensor else None,
        'sensors': [_sensor_payload(s) for s in sensors],
        'zones': _zone_payload(field, sensors)
    }

@app.patch('/api/v1/fields/{field_id}')
def update_field(
    field_id: int,
    payload: FieldUpdateRequest,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Update the mutable configuration of a farm block."""
    field = session.get(FieldModel, field_id)
    if not field:
        raise HTTPException(status_code=404, detail='Field not found')
    require_field_access(field, current_user)

    # ``exclude_unset`` keeps explicit nulls so a pause or a quiet-hours window can be
    # cleared. Only genuinely nullable columns accept null; a null for a required
    # column is a client error, not a 500 from writing None into a NOT NULL column.
    raw = payload.model_dump(exclude_unset=True)
    nullable = {
        'paused_until', 'quiet_hours_start', 'quiet_hours_end',
        'escalation_phone', 'farmer_chat_id', 'farmer_phone',
    }
    rejected = sorted(k for k, v in raw.items() if v is None and k not in nullable)
    if rejected:
        raise HTTPException(
            status_code=422,
            detail=f"These fields cannot be null: {', '.join(rejected)}"
        )
    data = {k: v for k, v in raw.items() if v is not None or k in nullable}
    if 'farmer_phone' in data and data['farmer_phone'] is None:
        # Phone is stored as an empty string (NOT NULL); null means "clear it".
        data['farmer_phone'] = ''

    # Agronomy must stay consistent before it is written
    validate_agronomy(
        data.get('crop_key', field.crop_key),
        data.get('growth_stage', field.growth_stage),
        data.get('soil_key', field.soil_key)
    )

    if 'timezone' in data:
        data['timezone'] = _validate_timezone(str(data['timezone']))
    if 'quiet_hours_start' in data:
        data['quiet_hours_start'] = _validate_clock(data['quiet_hours_start'], 'quiet_hours_start')
    if 'quiet_hours_end' in data:
        data['quiet_hours_end'] = _validate_clock(data['quiet_hours_end'], 'quiet_hours_end')
    if ('quiet_hours_start' in data) != ('quiet_hours_end' in data):
        raise HTTPException(
            status_code=400,
            detail='quiet_hours_start and quiet_hours_end must be updated together'
        )
    if 'language' in data:
        data['language'] = normalize_language(str(data['language']))
    if data.get('farmer_phone') is None and 'farmer_phone' in data:
        data.pop('farmer_phone')
    if 'name' in data:
        data['name'] = str(data['name']).strip()
        if not data['name']:
            raise HTTPException(status_code=400, detail='Field name cannot be empty')

    for key, value in data.items():
        setattr(field, key, value)

    session.add(field)
    session.commit()
    session.refresh(field)
    logger.info(f"[FIELD UPDATED] '{field.name}' (id={field.id}) by user {current_user.id}: {sorted(data.keys())}")
    return {'id': field.id, 'name': field.name, 'updated': sorted(data.keys()), 'active': field.active}

@app.delete('/api/v1/fields/{field_id}')
def deactivate_field(
    field_id: int,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Deactivate a farm block. The block keeps its history but stops dispatching."""
    field = session.get(FieldModel, field_id)
    if not field:
        raise HTTPException(status_code=404, detail='Field not found')
    require_field_access(field, current_user)

    field.active = False
    session.add(field)
    session.commit()
    logger.info(f"[FIELD DEACTIVATED] '{field.name}' (id={field.id}) by user {current_user.id}")
    return {'id': field.id, 'name': field.name, 'active': False}

@app.get('/api/v1/fields/{field_id}/sensors')
def list_field_sensors(
    field_id: int,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """List the probes registered for a farm block."""
    field = session.get(FieldModel, field_id)
    if not field:
        raise HTTPException(status_code=404, detail='Field not found')
    require_field_access(field, current_user)
    sensors = session.exec(select(SensorModel).where(SensorModel.field_id == field.id)).all()
    return {
        'field_id': field.id,
        'sensors': [_sensor_payload(s) for s in sensors],
        'zones': _zone_payload(field, sensors)
    }

@app.post('/api/v1/fields/{field_id}/sensors', status_code=status.HTTP_201_CREATED)
def register_field_sensor(
    field_id: int,
    payload: SensorCreateRequest,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Register a soil probe (DevEUI) against a farm block."""
    field = session.get(FieldModel, field_id)
    if not field:
        raise HTTPException(status_code=404, detail='Field not found')
    require_field_access(field, current_user)

    deveui = payload.deveui.strip()
    if not deveui:
        raise HTTPException(status_code=400, detail='DevEUI is required')
    existing = session.exec(select(SensorModel).where(SensorModel.deveui == deveui)).first()
    if existing:
        raise HTTPException(
            status_code=409,
            detail=f"Probe '{deveui}' is already registered"
            + (f" on field {existing.field_id}" if existing.field_id else ' without a field')
        )

    sensor = SensorModel(
        deveui=deveui,
        name=payload.name or f'Probe-{deveui[-4:]}',
        field_id=field.id,
        model_type=payload.model_type,
        install_depth_cm=payload.install_depth_cm,
        zone=payload.zone.strip() if payload.zone else None,
        valve_id=payload.valve_id.strip() if payload.valve_id else None,
        is_simulated=payload.is_simulated
    )
    session.add(sensor)
    session.commit()
    session.refresh(sensor)
    logger.info(f"[SENSOR REGISTERED] {deveui} -> field '{field.name}' (zone={sensor.zone})")
    return _sensor_payload(sensor)

@app.patch('/api/v1/sensors/{sensor_id}')
def update_sensor(
    sensor_id: int,
    payload: SensorUpdateRequest,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Update a probe (name, depth, zone, or move it to another block)."""
    sensor = session.get(SensorModel, sensor_id)
    if not sensor:
        raise HTTPException(status_code=404, detail='Sensor not found')
    if sensor.field_id:
        field = session.get(FieldModel, sensor.field_id)
        if field:
            require_field_access(field, current_user)
    elif current_user.role != 'admin':
        raise HTTPException(status_code=403, detail='Only administrators may edit an unbound probe')

    data = payload.model_dump(exclude_unset=True, exclude_none=True)
    if 'field_id' in data:
        target = session.get(FieldModel, data['field_id'])
        if not target:
            raise HTTPException(status_code=404, detail='Target field not found')
        require_field_access(target, current_user)
    if 'zone' in data and data['zone']:
        data['zone'] = str(data['zone']).strip()
    if 'valve_id' in data and data['valve_id']:
        data['valve_id'] = str(data['valve_id']).strip()

    for key, value in data.items():
        setattr(sensor, key, value)

    session.add(sensor)
    session.commit()
    session.refresh(sensor)
    return _sensor_payload(sensor)

@app.post('/api/v1/sensors/{sensor_id}/bind')
def bind_sensor(
    sensor_id: int,
    payload: SensorBindRequest,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Bind an existing probe (for example one auto-registered by a TTN uplink) to a block."""
    sensor = session.get(SensorModel, sensor_id)
    if not sensor:
        raise HTTPException(status_code=404, detail='Sensor not found')
    if sensor.field_id:
        current_field = session.get(FieldModel, sensor.field_id)
        if current_field:
            require_field_access(current_field, current_user)
    elif current_user.role != 'admin':
        # DevEUIs are transmitted over the air and are not secrets. Allowing any
        # authenticated grower to claim an orphaned probe would let them steal another
        # farm's sensor (or block its rightful owner, since DevEUI is unique).
        raise HTTPException(
            status_code=403,
            detail='Only administrators may bind an unregistered probe. Ask your installer to claim it.'
        )

    target = session.get(FieldModel, payload.field_id)
    if not target:
        raise HTTPException(status_code=404, detail='Target field not found')
    require_field_access(target, current_user)

    previous_field = sensor.field_id
    sensor.field_id = target.id
    if payload.zone:
        sensor.zone = payload.zone.strip()
    session.add(sensor)
    session.add(AuditLogModel(
        action='sensor_bound', actor=current_user.email, field_id=target.id,
        detail=f'{sensor.deveui} from field {previous_field} to {target.id}'
    ))
    session.commit()
    session.refresh(sensor)
    logger.info(f"[SENSOR BOUND] {sensor.deveui} -> field '{target.name}' (zone={sensor.zone})")
    return _sensor_payload(sensor)

@app.delete('/api/v1/sensors/{sensor_id}')
def delete_sensor(
    sensor_id: int,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Remove a probe registration together with its telemetry history."""
    sensor = session.get(SensorModel, sensor_id)
    if not sensor:
        raise HTTPException(status_code=404, detail='Sensor not found')
    if sensor.field_id:
        field = session.get(FieldModel, sensor.field_id)
        if field:
            require_field_access(field, current_user)
    elif current_user.role != 'admin':
        raise HTTPException(status_code=403, detail='Only administrators may delete an unbound probe')

    for reading in session.exec(
        select(TelemetryReadingModel).where(TelemetryReadingModel.sensor_id == sensor.id)
    ).all():
        session.delete(reading)
    deveui = sensor.deveui
    session.delete(sensor)
    session.commit()
    logger.info(f"[SENSOR REMOVED] {deveui}")
    return {'status': 'removed', 'deveui': deveui}

@app.get('/api/v1/fields/{field_id}/advisories')
def list_field_advisories(
    field_id: int,
    limit: int = Query(default=50, ge=1, le=500),
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Advisory history of a farm block (newest first)."""
    field = session.get(FieldModel, field_id)
    if not field:
        raise HTTPException(status_code=404, detail='Field not found')
    require_field_access(field, current_user)

    alerts = session.exec(
        select(AdvisoryAlertModel)
        .where(AdvisoryAlertModel.field_id == field_id)
        .order_by(AdvisoryAlertModel.timestamp.desc())
        .limit(limit)
    ).all()

    return {
        'field_id': field_id,
        'advisories': [
            {
                'id': a.id,
                'timestamp': _iso_utc(a.timestamp),
                'status': a.status,
                'soil_moisture_pct': a.soil_moisture_pct,
                'threshold_pct': a.threshold_pct,
                'forecast_et0_mm': a.forecast_et0_mm,
                'forecast_rain_mm': a.forecast_rain_mm,
                'net_depth_mm': a.recommended_depth_mm,
                'gross_depth_mm': a.recommended_gross_mm,
                'duration_minutes': a.recommended_duration_min,
                'start_time': a.recommended_start_time,
                'zone': a.zone,
                'urgency': a.urgency,
                'message': a.message_text
            }
            for a in alerts
        ]
    }

@app.get('/api/v1/fields/{field_id}/irrigations')
def list_field_irrigations(
    field_id: int,
    limit: int = Query(default=50, ge=1, le=500),
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Irrigation event history of a farm block (newest first)."""
    field = session.get(FieldModel, field_id)
    if not field:
        raise HTTPException(status_code=404, detail='Field not found')
    require_field_access(field, current_user)

    events = session.exec(
        select(IrrigationEventModel)
        .where(IrrigationEventModel.field_id == field_id)
        .order_by(IrrigationEventModel.timestamp.desc())
        .limit(limit)
    ).all()

    return {
        'field_id': field_id,
        'irrigations': [
            {
                'id': e.id,
                'timestamp': _iso_utc(e.timestamp),
                'net_depth_mm': e.depth_applied_mm,
                'duration_minutes': e.duration_minutes,
                'source': e.source,
                'notes': e.notes
            }
            for e in events
        ],
        'total_net_depth_mm': round(sum(e.depth_applied_mm for e in events), 1),
        'total_minutes': sum(e.duration_minutes for e in events)
    }

@app.get('/api/v1/fields/{field_id}/dispatches')
def list_field_dispatches(
    field_id: int,
    limit: int = Query(default=50, ge=1, le=500),
    status: Optional[str] = Query(default=None, description='Filter by status (sent/simulated/failed/skipped)'),
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Delivery audit trail of a farm block (newest first)."""
    field = session.get(FieldModel, field_id)
    if not field:
        raise HTTPException(status_code=404, detail='Field not found')
    require_field_access(field, current_user)

    statement = select(DispatchLogModel).where(DispatchLogModel.field_id == field_id)
    if status:
        statement = statement.where(DispatchLogModel.status == status)
    entries = session.exec(
        statement.order_by(DispatchLogModel.created_at.desc()).limit(limit)
    ).all()

    return {
        'field_id': field_id,
        'dispatches': [
            {
                'id': d.id,
                'created_at': _iso_utc(d.created_at),
                'channel': d.channel,
                'target': d.target,
                'status': d.status,
                'attempts': d.attempts,
                'detail': d.detail,
                'alert_id': d.alert_id
            }
            for d in entries
        ],
        'failed': sum(1 for d in entries if d.status in ('error', 'exception', 'failed')),
        'delivered': sum(1 for d in entries if d.status == 'sent'),
        'simulated': sum(1 for d in entries if d.status == 'simulated'),
        'skipped': sum(1 for d in entries if d.status == 'skipped'),
        'delivery_configured': settings.delivery_channel_configured,
    }

@app.get('/api/v1/fields/{field_id}/history')
def get_field_history(
    field_id: int,
    limit: int = Query(default=25, ge=1, le=200),
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Combined operational history of a farm block."""
    field = session.get(FieldModel, field_id)
    if not field:
        raise HTTPException(status_code=404, detail='Field not found')
    require_field_access(field, current_user)

    alerts = session.exec(
        select(AdvisoryAlertModel)
        .where(AdvisoryAlertModel.field_id == field_id)
        .order_by(AdvisoryAlertModel.timestamp.desc())
        .limit(limit)
    ).all()
    events = session.exec(
        select(IrrigationEventModel)
        .where(IrrigationEventModel.field_id == field_id)
        .order_by(IrrigationEventModel.timestamp.desc())
        .limit(limit)
    ).all()
    dispatches = session.exec(
        select(DispatchLogModel)
        .where(DispatchLogModel.field_id == field_id)
        .order_by(DispatchLogModel.created_at.desc())
        .limit(limit)
    ).all()

    # The headline totals are computed over the whole history, not over the page of
    # rows returned below. Counting the page silently capped "Applied (net)" at 25
    # events and under-reported the season.
    total_advisories = session.exec(
        select(func.count(AdvisoryAlertModel.id))
        .where(AdvisoryAlertModel.field_id == field_id)
    ).one()
    total_irrigations = session.exec(
        select(func.count(IrrigationEventModel.id))
        .where(IrrigationEventModel.field_id == field_id)
    ).one()
    total_dispatches = session.exec(
        select(func.count(DispatchLogModel.id))
        .where(DispatchLogModel.field_id == field_id)
    ).one()
    failed_dispatches = session.exec(
        select(func.count(DispatchLogModel.id))
        .where(DispatchLogModel.field_id == field_id)
        .where(DispatchLogModel.status.in_(('error', 'exception', 'failed')))
    ).one()
    applied_depth = session.exec(
        select(func.coalesce(func.sum(IrrigationEventModel.depth_applied_mm), 0.0))
        .where(IrrigationEventModel.field_id == field_id)
    ).one()
    applied_minutes = session.exec(
        select(func.coalesce(func.sum(IrrigationEventModel.duration_minutes), 0))
        .where(IrrigationEventModel.field_id == field_id)
    ).one()

    return {
        'field_id': field_id,
        'field_name': field.name,
        'summary': {
            # Totals cover the full history; the lists below are paginated.
            'advisories': int(total_advisories or 0),
            'irrigations': int(total_irrigations or 0),
            'dispatches': int(total_dispatches or 0),
            'failed_dispatches': int(failed_dispatches or 0),
            'applied_net_depth_mm': round(float(applied_depth or 0.0), 1),
            'applied_minutes': int(applied_minutes or 0),
            'last_advisory_at': _iso_utc(alerts[0].timestamp) if alerts else None,
            'last_irrigation_at': _iso_utc(events[0].timestamp) if events else None
        },
        'advisories': [
            {
                'id': a.id,
                'timestamp': _iso_utc(a.timestamp),
                'status': a.status,
                'net_depth_mm': a.recommended_depth_mm,
                'gross_depth_mm': a.recommended_gross_mm,
                'duration_minutes': a.recommended_duration_min,
                'start_time': a.recommended_start_time
            }
            for a in alerts
        ],
        'irrigations': [
            {
                'id': e.id,
                'timestamp': _iso_utc(e.timestamp),
                'net_depth_mm': e.depth_applied_mm,
                'duration_minutes': e.duration_minutes,
                'source': e.source,
                'notes': e.notes
            }
            for e in events
        ],
        'dispatches': [
            {
                'id': d.id,
                'created_at': _iso_utc(d.created_at),
                'channel': d.channel,
                'status': d.status,
                'attempts': d.attempts,
                'detail': d.detail
            }
            for d in dispatches
        ]
    }

@app.get('/api/v1/fields/{field_id}/actuation')
def get_field_actuation(
    field_id: int,
    limit: int = Query(default=25, ge=1, le=200),
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Valve plans and valve commands of a farm block (audit trail)."""
    field = session.get(FieldModel, field_id)
    if not field:
        raise HTTPException(status_code=404, detail='Field not found')
    require_field_access(field, current_user)

    events = list_actuation_events(session, field_id, limit)
    return {
        'field_id': field_id,
        'controller': 'http' if settings.VALVE_CONTROLLER_URL else 'simulated',
        'auto_actuation_enabled': settings.AUTO_ACTUATION_ENABLED,
        'events': [
            {
                'id': e.id,
                'created_at': _iso_utc(e.created_at),
                'zone': e.zone,
                'valve_id': e.valve_id,
                'status': e.status,
                'start_time': e.start_time,
                'duration_minutes': e.duration_minutes,
                'gross_depth_mm': e.gross_depth_mm,
                'net_depth_mm': e.net_depth_mm,
                'detail': e.detail
            }
            for e in events
        ]
    }

@app.post('/api/v1/fields/{field_id}/actuation/plan')
def create_field_actuation_plan(
    field_id: int,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Compute (and store) the valve plan for the current advisory. No hardware is touched."""
    field = session.get(FieldModel, field_id)
    if not field:
        raise HTTPException(status_code=404, detail='Field not found')
    require_field_access(field, current_user)

    sensors = session.exec(select(SensorModel).where(SensorModel.field_id == field.id)).all()
    critical = AgronomicAdvisor.select_critical_zone(field, sensors)
    if critical:
        sensor, zone, valve_id, moisture, stale_hours = critical
    else:
        sensor, zone, valve_id = (sensors[0] if sensors else None), None, None
        moisture, stale_hours = None, None

    data = assess_sensor_data(sensor)
    if not data.can_advise:
        raise HTTPException(status_code=409, detail=f'No irrigation plan: {data.reason}')

    weather = WeatherService.get_forecast(field.latitude, field.longitude)
    decision = AgronomicAdvisor.evaluate_field(
        field, moisture, weather,
        hours_since_reading=stale_hours if stale_hours is not None else data.age_hours,
        zone=zone, valve_id=valve_id,
        data_quality=data.quality, data_source=data.source
    )
    plan = build_plan(field, decision)
    if plan is None:
        return {'field_id': field_id, 'plan': None, 'reason': decision.reason, 'action_required': False}

    event = record_actuation_event(session, plan, status='planned', detail=decision.reason)
    return {
        'field_id': field_id,
        'action_required': True,
        'plan': plan.to_dict(),
        'event_id': event.id,
        'reason': decision.reason
    }

@app.post('/api/v1/fields/{field_id}/actuation/execute')
def execute_field_actuation(
    field_id: int,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Hand the valve plan to the controller (simulated unless a gateway is configured)."""
    field = session.get(FieldModel, field_id)
    if not field:
        raise HTTPException(status_code=404, detail='Field not found')
    require_field_access(field, current_user)

    sensors = session.exec(select(SensorModel).where(SensorModel.field_id == field.id)).all()
    critical = AgronomicAdvisor.select_critical_zone(field, sensors)
    if critical:
        sensor, zone, valve_id, moisture, stale_hours = critical
    else:
        sensor, zone, valve_id = (sensors[0] if sensors else None), None, None
        moisture, stale_hours = None, None

    data = assess_sensor_data(sensor)
    if not data.can_advise:
        raise HTTPException(status_code=409, detail=f'No valve plan: {data.reason}')

    weather = WeatherService.get_forecast(field.latitude, field.longitude)
    decision = AgronomicAdvisor.evaluate_field(
        field, moisture, weather,
        hours_since_reading=stale_hours if stale_hours is not None else data.age_hours,
        zone=zone, valve_id=valve_id,
        data_quality=data.quality, data_source=data.source
    )
    plan = build_plan(field, decision)
    if plan is None:
        raise HTTPException(status_code=409, detail='No irrigation required at the moment')

    result = execute_actuation_plan(session, plan)
    return {'field_id': field_id, **result}

@app.get('/api/v1/fields/{field_id}/telemetry')
def get_field_telemetry(
    field_id: int,
    limit: int = Query(default=100, ge=1, le=500),
    sensor_id: Optional[int] = Query(default=None, description='Only this probe'),
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Historical telemetry for every probe of a block (owner or admin only)."""
    enforce_rate_limit(
        api_limiter, f'api:{current_user.id}', settings.API_RATE_LIMIT_PER_MINUTE, 60,
        'API rate limit exceeded'
    )
    field = session.get(FieldModel, field_id)
    if not field:
        raise HTTPException(status_code=404, detail='Field not found')
    require_field_access(field, current_user)

    sensors = session.exec(select(SensorModel).where(SensorModel.field_id == field_id)).all()
    if sensor_id is not None:
        sensors = [s for s in sensors if s.id == sensor_id]
    if not sensors:
        return {'readings': [], 'sensors': [], 'sensor': None}

    sensor_ids = [s.id for s in sensors]
    readings = session.exec(
        select(TelemetryReadingModel)
        .where(TelemetryReadingModel.sensor_id.in_(sensor_ids))
        .order_by(TelemetryReadingModel.timestamp.desc())
        .limit(limit)
    ).all()
    sensors_by_id = {s.id: s for s in sensors}
    primary = select_primary_sensor(sensors)

    return {
        'sensor': _sensor_payload(primary),
        'sensors': [_sensor_payload(s) for s in sensors],
        'readings': [
            {
                'sensor_id': r.sensor_id,
                'sensor_name': sensors_by_id.get(r.sensor_id).name if sensors_by_id.get(r.sensor_id) else None,
                'timestamp': _iso_utc(r.timestamp),
                'soil_moisture_pct': r.soil_moisture_pct,
                'soil_temp_c': r.soil_temp_c,
                'battery_volts': r.battery_volts,
                'rssi': r.rssi,
                'source': r.source,
                'deep_percolation': r.deep_percolation,
            }
            for r in reversed(readings)
        ]
    }

# ==========================================
# 3. IoT Ingestion: TTN / LoRaWAN Webhook
# ==========================================

@app.post('/api/v1/telemetry/ttn')
def receive_ttn_uplink(
    payload: Dict[str, Any],
    request: Request,
    x_ttn_webhook_secret: Optional[str] = Header(default=None, alias='X-TTN-Webhook-Secret'),
    authorization: Optional[str] = Header(default=None),
    session: Session = Depends(get_session)
):
    """Production webhook for The Things Network (TTN v3) / ChirpStack uplinks with authentication."""
    enforce_rate_limit(
        webhook_limiter,
        f'ttn:{client_key(request)}',
        settings.WEBHOOK_RATE_LIMIT_PER_MINUTE,
        60,
        'Telemetry ingestion rate limit exceeded'
    )
    # Fail closed. Without a configured secret (or the explicit test-only bypass) the
    # endpoint refuses traffic: an open ingestion path lets anyone inject soil readings
    # and steer the agronomic model.
    if settings.TTN_WEBHOOK_SECRET:
        token = x_ttn_webhook_secret or (authorization.replace('Bearer ', '') if authorization else None)
        if token != settings.TTN_WEBHOOK_SECRET:
            logger.warning("[SECURITY] Rejected unauthorized TTN uplink payload")
            raise HTTPException(status_code=status.HTTP_401_UNAUTHORIZED, detail='Invalid TTN webhook token')
    elif not settings.ALLOW_UNVERIFIED_WEBHOOKS:
        logger.error("[SECURITY] TTN_WEBHOOK_SECRET is not configured")
        raise HTTPException(
            status_code=status.HTTP_503_SERVICE_UNAVAILABLE,
            detail='Telemetry ingestion is not configured (TTN_WEBHOOK_SECRET missing)'
        )

    decoded = LoRaWANDecoder.decode_ttn_webhook(payload)
    deveui = decoded['deveui']

    sensor = session.exec(select(SensorModel).where(SensorModel.deveui == deveui)).first()
    previous_60cm = sensor.moisture_60cm_pct if sensor else None

    # Effective root-zone moisture: weighted 25/50/25 over the reported depths.
    effective_moisture, moisture_source = WaterBalanceEngine.compute_root_zone_moisture(
        moisture_15cm_pct=decoded.get('moisture_15cm_pct'),
        moisture_30cm_pct=decoded.get('moisture_30cm_pct'),
        moisture_60cm_pct=decoded.get('moisture_60cm_pct'),
        fallback_pct=decoded.get('soil_moisture_pct')
    )
    deep_percolation = WaterBalanceEngine.detect_deep_percolation(
        previous_60cm_pct=previous_60cm,
        current_60cm_pct=decoded.get('moisture_60cm_pct')
    )

    now = datetime.now(timezone.utc)
    if not sensor:
        sensor = SensorModel(
            deveui=deveui,
            name=f'Probe-{deveui[-4:]}',
            battery_volts=decoded.get('battery_volts'),
            last_moisture_pct=effective_moisture,
            last_temp_c=decoded.get('soil_temp_c'),
            last_seen=now,
            last_measurement_at=now if effective_moisture is not None else None,
            last_reading_source='ttn' if effective_moisture is not None else None,
        )
        session.add(sensor)
        session.commit()
        session.refresh(sensor)
        logger.info(f"[AUTO-REGISTER] Registered new probe: {deveui}")
    else:
        if decoded.get('battery_volts') is not None:
            sensor.battery_volts = decoded['battery_volts']
        if decoded.get('soil_temp_c') is not None:
            sensor.last_temp_c = decoded['soil_temp_c']
        # A heartbeat proves liveness, not soil water. Only an actual measurement may
        # overwrite the last reading or refresh its age. Legacy rows have no separate
        # measurement timestamp; preserve the old last_seen as their reading time
        # before the heartbeat overwrites it.
        if effective_moisture is not None:
            sensor.last_moisture_pct = effective_moisture
            sensor.last_measurement_at = now
            sensor.last_reading_source = 'ttn'
        elif sensor.last_measurement_at is None and sensor.last_moisture_pct is not None:
            sensor.last_measurement_at = sensor.last_seen
        sensor.last_seen = now
        session.add(sensor)

    sensor.moisture_15cm_pct = decoded.get('moisture_15cm_pct', sensor.moisture_15cm_pct)
    sensor.moisture_30cm_pct = decoded.get('moisture_30cm_pct', sensor.moisture_30cm_pct)
    sensor.moisture_60cm_pct = decoded.get('moisture_60cm_pct', sensor.moisture_60cm_pct)
    sensor.soil_ec_us_cm = decoded.get('soil_ec_us_cm', sensor.soil_ec_us_cm)
    sensor.deep_percolation = deep_percolation
    session.add(sensor)

    if effective_moisture is not None:
        session.add(TelemetryReadingModel(
            sensor_id=sensor.id,
            timestamp=now,
            soil_moisture_pct=effective_moisture,
            soil_temp_c=decoded.get('soil_temp_c'),
            battery_volts=decoded.get('battery_volts'),
            rssi=decoded.get('rssi'),
            snr=decoded.get('snr'),
            moisture_15cm_pct=decoded.get('moisture_15cm_pct'),
            moisture_30cm_pct=decoded.get('moisture_30cm_pct'),
            moisture_60cm_pct=decoded.get('moisture_60cm_pct'),
            soil_ec_us_cm=decoded.get('soil_ec_us_cm'),
            deep_percolation=deep_percolation,
            source='ttn',
        ))
    session.commit()

    if effective_moisture is None:
        inc('terraflux_uplink_no_measurement_total')
        logger.warning(f"[TELEMETRY] {deveui} | uplink carried no soil measurement - last reading preserved")
        return {
            'status': 'no_measurement',
            'sensor_id': sensor.id,
            'moisture': None,
            'moisture_source': moisture_source,
            'deep_percolation': deep_percolation
        }

    inc('terraflux_uplink_total')
    logger.info(
        f"[TELEMETRY] {deveui} | VWC(root zone) {effective_moisture:.1f}% ({moisture_source})"
        + (" | deep percolation detected" if deep_percolation else "")
    )

    return {
        'status': 'processed',
        'sensor_id': sensor.id,
        'moisture': effective_moisture,
        'moisture_source': moisture_source,
        'deep_percolation': deep_percolation
    }

# ==========================================
# 4. Agronomic Advisory & WhatsApp Dispatch
# ==========================================

@app.post('/api/v1/advisory/evaluate/{field_id}')
def evaluate_field_advisory(
    field_id: int,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Run FAO-56 decision engine on live field sensor and weather forecast (owner or admin only)."""
    enforce_rate_limit(
        api_limiter, f'api:{current_user.id}', settings.API_RATE_LIMIT_PER_MINUTE, 60,
        'API rate limit exceeded'
    )
    field = session.get(FieldModel, field_id)
    if not field:
        raise HTTPException(status_code=404, detail='Field not found')
    require_field_access(field, current_user)

    sensors = session.exec(select(SensorModel).where(SensorModel.field_id == field.id)).all()
    sensor = select_primary_sensor(sensors)
    current_moisture = usable_moisture(sensor)
    stale_hours = hours_since_reading(sensor)
    zone = None
    valve_id = None

    # Zone level advisory: the driest / most stressed zone decides the recommendation.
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
    message_text = WhatsAppFormatter.format_daily_advisory(field, decision, weather)

    # Refuse to create an advisory (and to message the grower) without a fresh reading.
    if not data.can_advise:
        inc('terraflux_advisory_no_data_total', {'quality': decision.data_quality})
        return {
            'field_id': field.id,
            'field_name': field.name,
            'status': 'no_data',
            'data_quality': decision.data_quality,
            'data_age_hours': round(data.age_hours, 1),
            'message': message_text,
            'decision': {
                'should_irrigate': False,
                'urgency': decision.urgency,
                'target_depth_mm': 0.0,
                'gross_depth_mm': 0.0,
                'duration_minutes': 0,
                'start_time': decision.optimal_start_time,
                'zone': decision.zone,
                'valve_id': decision.valve_id,
                'reason': decision.reason,
                'data_quality': decision.data_quality,
            },
            'alert_id': None,
        }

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

    # Deliver through every configured channel; every attempt is persisted.
    dispatch_result = AdvisoryDispatcher.dispatch(
        session=session, field=field, alert=alert, decision=decision, weather=weather
    )

    inc('terraflux_advisory_total', {'urgency': decision.urgency})
    mark_event('last_advisory_at')
    return {
        'field_id': field.id,
        'field_name': field.name,
        'status': 'ok',
        'data_quality': decision.data_quality,
        'data_age_hours': decision.data_age_hours,
        'decision': {
            'should_irrigate': decision.should_irrigate,
            'urgency': decision.urgency,
            'target_depth_mm': decision.target_depth_mm,
            'gross_depth_mm': decision.gross_depth_mm,
            'duration_minutes': decision.duration_minutes,
            'start_time': decision.optimal_start_time,
            'zone': decision.zone,
            'valve_id': decision.valve_id,
            'reason': decision.reason,
            'data_quality': decision.data_quality,
        },
        'zones': _zone_payload(field, sensors),
        'weather': {
            'et0_today_mm': weather.et0_today_mm,
            'et0_tomorrow_mm': weather.et0_tomorrow_mm,
            'rain_48h_mm': weather.rain_next_48h_mm,
            'max_temp_c': weather.max_temp_tomorrow_c
        },
        'whatsapp_message': message_text,
        'dispatch': dispatch_result.to_dict(),
        'alert_id': alert.id
    }

# ==========================================
# 5. WhatsApp Inbound Webhook (Twilio / Meta)
# ==========================================

def _handle_whatsapp_message(from_number: str, body: str) -> str:
    """Run the synchronous command handler with its own session (threadpool safe)."""
    with Session(engine) as session:
        return WhatsAppCommandHandler.handle_incoming_message(session, from_number, body)


def _verify_meta_signature(raw_body: bytes, signature: Optional[str]) -> bool:
    """Verify Meta's X-Hub-Signature-256 (HMAC-SHA256 of the raw request body)."""
    secret = settings.META_APP_SECRET
    if not secret:
        return bool(settings.ALLOW_UNVERIFIED_WEBHOOKS and not settings.is_production)
    if not signature or not signature.startswith('sha256='):
        return False
    expected = 'sha256=' + hmac.new(secret.encode('utf-8'), raw_body, hashlib.sha256).hexdigest()
    return hmac.compare_digest(expected, signature)


def _extract_meta_message(json_data: Dict[str, Any]) -> tuple:
    """Extract (from, body) from a Meta Cloud API webhook payload.

    Meta nests messages under entry[0].changes[0].value, unlike Twilio's flat form
    payload. Returning ('', '') for a status callback keeps delivery receipts out of
    the command handler.
    """
    try:
        value = json_data['entry'][0]['changes'][0]['value']
        messages = value.get('messages') or []
        if not messages:
            return '', ''
        message = messages[0]
        sender = str(message.get('from', '')).strip()
        if sender and not sender.startswith('+'):
            sender = '+' + sender.lstrip('0')
        text = (message.get('text') or {}).get('body', '')
        return sender, text
    except (KeyError, IndexError, TypeError):
        return '', ''


@app.post('/api/v1/whatsapp/webhook')
async def handle_whatsapp_webhook(
    request: Request,
    x_twilio_signature: Optional[str] = Header(default=None, alias='X-Twilio-Signature'),
    x_hub_signature_256: Optional[str] = Header(default=None, alias='X-Hub-Signature-256'),
):
    """Inbound Twilio / Meta WhatsApp replies with cryptographic signature check.

    There is no fallback sender: an empty or unsigned payload is rejected instead of
    being attributed to the first seeded grower.
    """
    enforce_rate_limit(
        webhook_limiter,
        f'whatsapp:{client_key(request)}',
        settings.WEBHOOK_RATE_LIMIT_PER_MINUTE,
        60,
        'Webhook rate limit exceeded'
    )
    content_type = request.headers.get('content-type', '')
    from_number = ''
    body = ''
    params_dict: Dict[str, Any] = {}
    raw_body = b''
    is_meta = False

    if 'application/json' in content_type:
        raw_body = await request.body()
        try:
            json_data = await request.json()
        except Exception:
            raise HTTPException(status_code=400, detail='Invalid JSON payload')
        params_dict = json_data
        is_meta = 'entry' in json_data
        if is_meta:
            from_number, body = _extract_meta_message(json_data)
            if not from_number and not body:
                # A delivery-status callback: acknowledge, do not treat as a command.
                return {'status': 'ignored', 'reason': 'meta_status_callback'}
        else:
            from_number = str(json_data.get('From', json_data.get('from', '')) or '')
            body = str(json_data.get('Body', json_data.get('body', '')) or '')
    else:
        try:
            form_data = await request.form()
        except Exception:
            raise HTTPException(status_code=400, detail='Expected form-encoded payload')
        from_number = str(form_data.get('From', '') or '')
        body = str(form_data.get('Body', '') or '')
        params_dict = dict(form_data)

    from_number = from_number.replace('whatsapp:', '').strip()
    if not from_number:
        raise HTTPException(status_code=400, detail='Missing WhatsApp sender (From)')

    if is_meta:
        # Meta signs the raw body with the app secret; a Twilio signature is meaningless
        # for this payload. Without a configured secret the webhook fails closed.
        if not settings.META_APP_SECRET and settings.webhook_auth_required:
            logger.error("[SECURITY] META_APP_SECRET is not configured while webhook auth is enforced")
            raise HTTPException(
                status_code=status.HTTP_503_SERVICE_UNAVAILABLE,
                detail='Meta webhook authentication is not configured'
            )
        if not _verify_meta_signature(raw_body, x_hub_signature_256):
            logger.warning("[SECURITY] Rejected invalid Meta webhook signature")
            raise HTTPException(status_code=status.HTTP_403_FORBIDDEN, detail='Invalid Meta signature')
    # Verify the Twilio signature whenever auth is enforced or a token is configured.
    elif settings.webhook_auth_required or settings.TWILIO_AUTH_TOKEN:
        if not settings.TWILIO_AUTH_TOKEN:
            logger.error("[SECURITY] TWILIO_AUTH_TOKEN is not configured while webhook auth is enforced")
            raise HTTPException(
                status_code=status.HTTP_503_SERVICE_UNAVAILABLE,
                detail='Webhook authentication is not configured'
            )
        # Twilio signs the public URL. Behind a TLS proxy the app sees http://, so a
        # configured PUBLIC_BASE_URL is used for the canonical signature base.
        base = settings.PUBLIC_BASE_URL.rstrip('/') if settings.PUBLIC_BASE_URL else None
        signed_url = f'{base}{request.url.path}' if base else str(request.url)
        is_valid = TwilioWhatsAppClient.validate_signature(signed_url, params_dict, x_twilio_signature)
        if not is_valid:
            logger.warning("[SECURITY] Rejected invalid Twilio webhook signature")
            raise HTTPException(status_code=status.HTTP_403_FORBIDDEN, detail='Invalid Twilio signature')
    elif not settings.ALLOW_UNVERIFIED_WEBHOOKS:
        logger.error("[SECURITY] WhatsApp webhook received without a configured secret")
        raise HTTPException(
            status_code=status.HTTP_503_SERVICE_UNAVAILABLE,
            detail='WhatsApp webhook authentication is not configured'
        )

    reply_text = await asyncio.to_thread(_handle_whatsapp_message, from_number, body)
    inc('terraflux_webhook_total', {'channel': 'whatsapp'})

    accept = request.headers.get('accept', '')
    if 'xml' in accept:
        # TwiML is XML: an unescaped '&' in a field name would break the response.
        xml_resp = (
            '<?xml version="1.0" encoding="UTF-8"?>'
            f'<Response><Message>{xml_escape(reply_text)}</Message></Response>'
        )
        return HTMLResponse(content=xml_resp, media_type='application/xml')

    return {'reply': reply_text, 'to': from_number}

# ==========================================
# 5b. Telegram Inbound Webhook & Callback Engine
# ==========================================

@app.post('/api/v1/telegram/webhook')
async def handle_telegram_webhook(
    request: Request,
    x_telegram_bot_api_secret_token: Optional[str] = Header(default=None, alias='X-Telegram-Bot-Api-Secret-Token'),
):
    """Inbound Telegram Bot updates and interactive inline button callbacks."""
    enforce_rate_limit(
        webhook_limiter,
        f'telegram:{client_key(request)}',
        settings.WEBHOOK_RATE_LIMIT_PER_MINUTE,
        60,
        'Webhook rate limit exceeded'
    )
    if settings.TELEGRAM_WEBHOOK_SECRET:
        if x_telegram_bot_api_secret_token != settings.TELEGRAM_WEBHOOK_SECRET:
            logger.warning("[SECURITY] Rejected unauthorized Telegram webhook secret token")
            raise HTTPException(status_code=status.HTTP_401_UNAUTHORIZED, detail='Invalid secret token')
    elif settings.webhook_auth_required:
        logger.error("[SECURITY] TELEGRAM_WEBHOOK_SECRET is not configured while webhook auth is enforced")
        raise HTTPException(
            status_code=status.HTTP_503_SERVICE_UNAVAILABLE,
            detail='Telegram webhook authentication is not configured'
        )
    elif not settings.ALLOW_UNVERIFIED_WEBHOOKS:
        raise HTTPException(
            status_code=status.HTTP_503_SERVICE_UNAVAILABLE,
            detail='Telegram webhook authentication is not configured'
        )

    try:
        update_data = await request.json()
    except Exception:
        raise HTTPException(status_code=status.HTTP_400_BAD_REQUEST, detail='Invalid JSON payload')

    def _process() -> Dict[str, Any]:
        with Session(engine) as session:
            return WhatsAppCommandHandler.handle_telegram_update(session, update_data)

    # The handler performs blocking DB work and an outbound Telegram call. Running it
    # in a thread keeps one slow chat reply from stalling every request in the worker.
    result = await asyncio.to_thread(_process)
    inc('terraflux_webhook_total', {'channel': 'telegram'})
    return result

@app.post('/api/v1/dev/simulator/message')
def simulator_message(
    payload: SimulatorMessageRequest,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Authenticated replacement for the dashboard's virtual phone.

    The browser previously posted straight to the Telegram webhook without its secret,
    so the demo either returned 401 or acted as an unrelated chat id. This endpoint
    resolves the block from the authenticated owner and never touches a real chat.
    """
    if not settings.simulator_enabled:
        raise HTTPException(
            status_code=status.HTTP_403_FORBIDDEN,
            detail='The message simulator is disabled on this deployment'
        )
    enforce_rate_limit(
        api_limiter, f'api:{current_user.id}', settings.API_RATE_LIMIT_PER_MINUTE, 60,
        'API rate limit exceeded'
    )
    field = session.get(FieldModel, payload.field_id)
    if not field:
        raise HTTPException(status_code=404, detail='Field not found')
    require_field_access(field, current_user)

    # Resolve the block directly. Using a synthetic chat id would make the handler look
    # up a field that does not exist, which broke every block created before onboarding.
    sender = field.farmer_chat_id or f'simulator:{field.id}'
    reply_text = WhatsAppCommandHandler.handle_incoming_message(
        session, sender, payload.text, preset_field=field
    )
    return {'field_id': field.id, 'reply': reply_text, 'simulated': True}

# ==========================================
# 6. Interactive Simulation & Scenarios
# ==========================================

@app.post('/api/v1/simulation/run')
def run_simulation(
    field_id: int = Query(default=1),
    days: int = Query(default=14, ge=1, le=90),
    scenario: str = Query(default='drought', pattern='^(drought|normal|wet)$'),
    initial_moisture: float = Query(default=24.0, ge=0.0, le=60.0),
    persist: bool = Query(
        default=False,
        description='Persist the simulated timeline into the database. Off by default so a '
                    'playground run can never overwrite real probe readings.'
    ),
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Simulates physical soil drying curve and generates telemetry timeline (owner or admin only)."""
    if not settings.simulator_enabled:
        raise HTTPException(
            status_code=status.HTTP_403_FORBIDDEN,
            detail='The simulation playground is disabled on this deployment'
        )
    enforce_rate_limit(
        api_limiter, f'api:{current_user.id}', settings.API_RATE_LIMIT_PER_MINUTE, 60,
        'API rate limit exceeded'
    )
    field = session.get(FieldModel, field_id)
    if not field:
        raise HTTPException(status_code=404, detail='Field not found')
    require_field_access(field, current_user)

    sensor = session.exec(select(SensorModel).where(SensorModel.field_id == field.id)).first()
    simulator = SoilSensorSimulator(field, initial_moisture_pct=initial_moisture)
    
    sim_timeline = simulator.run_scenario(days=days, scenario_type=scenario)

    if persist:
        # A playground must never overwrite a physical probe. Only a probe explicitly
        # marked as simulated may receive a synthetic timeline.
        if sensor is None or not sensor.is_simulated:
            raise HTTPException(
                status_code=409,
                detail='persist=true requires a simulated probe; a physical probe is never overwritten'
            )
        last_step = sim_timeline[-1]
        sensor.last_moisture_pct = last_step.soil_moisture_pct
        sensor.last_temp_c = last_step.soil_temp_c
        sensor.battery_volts = last_step.battery_volts
        sensor.last_seen = datetime.now(timezone.utc)
        sensor.last_measurement_at = sensor.last_seen
        sensor.last_reading_source = 'simulation'
        session.add(sensor)

        for item in sim_timeline[::3]:
            rec = TelemetryReadingModel(
                sensor_id=sensor.id,
                timestamp=item.timestamp,
                soil_moisture_pct=item.soil_moisture_pct,
                soil_temp_c=item.soil_temp_c,
                battery_volts=item.battery_volts,
                source='simulation'
            )
            session.add(rec)
        session.commit()

    soil_status = WaterBalanceEngine.analyze_soil_status(
        current_moisture_pct=sim_timeline[-1].soil_moisture_pct,
        crop_key=field.crop_key,
        growth_stage=field.growth_stage,
        soil_key=field.soil_key
    )

    return {
        'field_id': field.id,
        'scenario': scenario,
        'days': days,
        'final_status': {
            'moisture_pct': sim_timeline[-1].soil_moisture_pct,
            'threshold_pct': soil_status.threshold_moisture_pct,
            'is_stressed': soil_status.is_stressed,
            'stress_index': soil_status.stress_index
        },
        'timeline': [
            {
                'timestamp': _iso_utc(s.timestamp),
                'soil_moisture_pct': s.soil_moisture_pct,
                'soil_temp_c': s.soil_temp_c,
                'battery_volts': s.battery_volts,
                'etc_mm': s.etc_mm,
                'rain_mm': s.rain_mm,
                'drainage_mm': s.drainage_mm,
                'stress_index': s.stress_index
            }
            for s in sim_timeline
        ]
    }

# ==========================================
# 7. Hardware BOM & Farm Economics Calculator
# ==========================================

@app.post('/api/v1/economics/evaluate')
def evaluate_bom_economics(
    farm_area_ha: float = Query(default=20.0, gt=0, le=10000),
    probes_count: int = Query(default=3, ge=1, le=500),
    water_tariff_eur_m3: float = Query(default=1.20, ge=0, le=20),
    crop_type: str = Query(default='grapevine', pattern='^(grapevine|apple|maize|olive)$'),
    include_gateway: bool = Query(default=False),
    hardware_tier: str = Query(default='diy', pattern='^(diy|cots)$')
):
    """Calculates BOM cost breakdown, farmer water bill savings, and payback period."""
    report = BOMEconomicsModel.evaluate_economics(
        farm_area_ha=farm_area_ha,
        probes_count=probes_count,
        water_tariff_eur_m3=water_tariff_eur_m3,
        crop_type=crop_type,
        include_gateway=include_gateway,
        hardware_tier=hardware_tier
    )
    return report

# ==========================================
# 7b. Privacy: export and erasure (GDPR surface)
# ==========================================

@app.get('/api/v1/privacy/export')
def export_my_data(
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Export every record TerraFlux holds about the signed-in account."""
    fields = session.exec(select(FieldModel).where(FieldModel.user_id == current_user.id)).all()
    field_ids = [f.id for f in fields]
    sensors = session.exec(select(SensorModel).where(SensorModel.field_id.in_(field_ids))).all() if field_ids else []
    sensor_ids = [s.id for s in sensors]
    payload = {
        'format_version': 1,
        'exported_at': datetime.now(timezone.utc).isoformat(),
        'account': {
            'id': current_user.id, 'email': current_user.email, 'full_name': current_user.full_name,
            'role': current_user.role, 'created_at': _iso_utc(current_user.created_at),
            'last_login_at': _iso_utc(current_user.last_login_at),
        },
        'fields': [
            {
                'id': f.id, 'name': f.name, 'location': f.location_name,
                'latitude': f.latitude, 'longitude': f.longitude, 'area_ha': f.area_ha,
                'crop_key': f.crop_key, 'growth_stage': f.growth_stage, 'soil_key': f.soil_key,
                'farmer_name': f.farmer_name, 'farmer_phone': f.farmer_phone,
                'farmer_chat_id': f.farmer_chat_id, 'timezone': f.timezone,
                'created_at': _iso_utc(f.created_at),
            }
            for f in fields
        ],
        'sensors': [_sensor_payload(s) for s in sensors],
        'telemetry': [
            {
                'sensor_id': r.sensor_id, 'timestamp': _iso_utc(r.timestamp),
                'soil_moisture_pct': r.soil_moisture_pct, 'soil_temp_c': r.soil_temp_c,
                'battery_volts': r.battery_volts, 'source': r.source,
            }
            for r in (session.exec(
                select(TelemetryReadingModel)
                .where(TelemetryReadingModel.sensor_id.in_(sensor_ids))
                .order_by(TelemetryReadingModel.timestamp)
            ).all() if sensor_ids else [])
        ],
        'advisories': [
            {
                'id': a.id, 'timestamp': _iso_utc(a.timestamp), 'status': a.status,
                'soil_moisture_pct': a.soil_moisture_pct, 'threshold_pct': a.threshold_pct,
                'net_depth_mm': a.recommended_depth_mm, 'gross_depth_mm': a.recommended_gross_mm,
                'zone': a.zone, 'urgency': a.urgency, 'message': a.message_text,
            }
            for a in (session.exec(
                select(AdvisoryAlertModel).where(AdvisoryAlertModel.field_id.in_(field_ids))
                .order_by(AdvisoryAlertModel.timestamp)
            ).all() if field_ids else [])
        ],
        'irrigations': [
            {
                'id': e.id, 'timestamp': _iso_utc(e.timestamp), 'net_depth_mm': e.depth_applied_mm,
                'duration_minutes': e.duration_minutes, 'zone': e.zone, 'source': e.source,
                'notes': e.notes,
            }
            for e in (session.exec(
                select(IrrigationEventModel).where(IrrigationEventModel.field_id.in_(field_ids))
                .order_by(IrrigationEventModel.timestamp)
            ).all() if field_ids else [])
        ],
        'dispatches': [
            {
                'id': d.id, 'created_at': _iso_utc(d.created_at), 'channel': d.channel,
                'status': d.status, 'attempts': d.attempts, 'detail': d.detail,
            }
            for d in (session.exec(
                select(DispatchLogModel).where(DispatchLogModel.field_id.in_(field_ids))
                .order_by(DispatchLogModel.created_at)
            ).all() if field_ids else [])
        ],
    }
    return payload

@app.delete('/api/v1/privacy/account')
def delete_my_account(
    payload: AccountDeleteRequest,
    current_user: UserModel = Depends(get_current_user),
    session: Session = Depends(get_session)
):
    """Erase the signed-in account and every farm record it owns.

    Password confirmation is required. The last active administrator cannot be
    erased, because that would leave an unadministrable deployment.
    """
    if not verify_password(payload.password, current_user.hashed_password):
        raise HTTPException(status_code=400, detail='Password is incorrect')
    if current_user.role == 'admin':
        other_admins = session.exec(
            select(func.count(UserModel.id))
            .where(UserModel.role == 'admin')
            .where(UserModel.is_active)
            .where(UserModel.id != current_user.id)
        ).one()
        if not other_admins:
            raise HTTPException(
                status_code=400,
                detail='Cannot erase the last active administrator. Promote another account first.'
            )

    fields = session.exec(select(FieldModel).where(FieldModel.user_id == current_user.id)).all()
    field_ids = [f.id for f in fields]
    sensors = session.exec(select(SensorModel).where(SensorModel.field_id.in_(field_ids))).all() if field_ids else []
    sensor_ids = [s.id for s in sensors]
    counts = {'fields': len(fields), 'sensors': len(sensors)}

    if sensor_ids:
        counts['telemetry'] = len(session.exec(
            select(TelemetryReadingModel).where(TelemetryReadingModel.sensor_id.in_(sensor_ids))
        ).all())
        session.exec(sa_delete(TelemetryReadingModel).where(TelemetryReadingModel.sensor_id.in_(sensor_ids)))
    if field_ids:
        for model, key in ((AdvisoryAlertModel, 'advisories'), (IrrigationEventModel, 'irrigations'),
                           (DispatchLogModel, 'dispatches'), (ActuationEventModel, 'actuations'),
                           (AuditLogModel, 'audit_entries')):
            counts[key] = len(session.exec(select(model).where(model.field_id.in_(field_ids))).all())
            session.exec(sa_delete(model).where(model.field_id.in_(field_ids)))
        session.exec(sa_delete(SensorModel).where(SensorModel.field_id.in_(field_ids)))
        session.exec(sa_delete(FieldModel).where(FieldModel.id.in_(field_ids)))

    session.exec(sa_delete(AuditLogModel).where(AuditLogModel.actor == current_user.email))
    session.exec(sa_delete(UserModel).where(UserModel.id == current_user.id))
    session.commit()
    logger.info(f"[PRIVACY] Account {current_user.id} erased with {counts}")
    return {'status': 'erased', 'deleted': counts}

# ==========================================
# 8. Dashboard Web UI
# ==========================================

@app.get('/', response_class=HTMLResponse)
def index_page():
    html_path = pathlib.Path(__file__).resolve().parent.parent / 'ui' / 'templates' / 'index.html'
    if not html_path.exists():
        html_path = pathlib.Path('src/ui/templates/index.html')
    if html_path.exists():
        content = html_path.read_text(encoding='utf-8')
        if not settings.simulator_enabled:
            content = content.replace(
                'id="simulator-panel"', 'id="simulator-panel" style="display: none;"'
            ).replace(
                'id="simulation-playground"',
                'id="simulation-playground" style="display: none;"'
            )
        return HTMLResponse(
            content=content,
            headers={'Cache-Control': 'no-store, max-age=0'}
        )
    return HTMLResponse(content='<h2>FieldSense Irrigation Backend Running. UI template loading...</h2>')

if __name__ == '__main__':
    import uvicorn
    uvicorn.run('src.api.main:app', host='0.0.0.0', port=8000, reload=True)
