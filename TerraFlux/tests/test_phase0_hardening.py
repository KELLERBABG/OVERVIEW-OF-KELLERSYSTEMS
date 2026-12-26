"""Regression tests for the Phase 0 / Phase 1 remediation.

Each test pins one of the guarantees the remediation plan added:

* no published administrator credential, and a password lifecycle that works;
* invite links are strong, expiring and single use;
* no irrigation advice without a fresh measurement (and no fabricated values);
* delivery is only "delivered" when a channel actually sent;
* webhooks fail closed and empty payloads are rejected;
* orphan probes cannot be claimed by another tenant;
* Telegram retries cannot double-book a watering;
* operational surfaces (metrics, history totals, privacy export/erasure).
"""
import uuid
from datetime import datetime, timedelta, timezone

from sqlmodel import Session, select

from src.api.database import engine
from src.api.main import app
from src.core.config import settings
from src.core.models import (
    AdvisoryAlertModel,
    DispatchLogModel,
    FieldModel,
    IrrigationEventModel,
    SensorModel,
    UserModel,
)
from src.core.security import verify_password


def _unique_phone() -> str:
    return f'+49{uuid.uuid4().int % 10**9:09d}'


def _make_field(with_sensor: bool = True, **overrides) -> tuple:
    phone = overrides.pop('farmer_phone', _unique_phone())
    chat_id = overrides.pop('farmer_chat_id', None)
    with Session(engine) as session:
        field = FieldModel(
            name=overrides.pop('name', f'Hardening Block {uuid.uuid4().hex[:6]}'),
            crop_key='grapevine', growth_stage='mid_season', soil_key='sandy_loam',
            farmer_phone=phone, farmer_chat_id=chat_id, **overrides
        )
        session.add(field)
        session.commit()
        session.refresh(field)
        field_id = field.id
        if with_sensor:
            session.add(SensorModel(
                deveui=f'HARDEN{uuid.uuid4().hex[:10].upper()}',
                field_id=field_id,
                last_moisture_pct=15.0,
                last_temp_c=21.0,
                battery_volts=3.6,
                last_seen=datetime.now(timezone.utc),
                last_measurement_at=datetime.now(timezone.utc),
                last_reading_source='ttn',
            ))
            session.commit()
    return field_id, phone


def _sent(self, *args, **kwargs):
    return {'status': 'sent'}


# --------------------------------------------------------------------------------------
# P0-1: administrator credentials and password lifecycle
# --------------------------------------------------------------------------------------

def test_dashboard_ships_no_credentials_or_hardcoded_bot():
    from fastapi.testclient import TestClient as _TestClient
    html = _TestClient(app).get('/').text
    assert 'kaiserstuhl2026' not in html
    assert '/api/v1/dev/simulator/message' in html
    assert 't.me/terraflux_test_bot' not in html


def test_published_default_admin_password_is_not_active():
    with Session(engine) as session:
        admin = session.exec(select(UserModel).where(UserModel.role == 'admin')).first()
        assert admin is not None
        assert verify_password('kaiserstuhl2026', admin.hashed_password) is False


def test_legacy_published_password_is_revoked(client, monkeypatch):
    """An upgraded database must not keep accepting the old public password."""
    from src.api.database import LEGACY_ADMIN_PASSWORD, ensure_bootstrap_admin
    from src.core.security import hash_password as _hash

    with Session(engine) as session:
        admin = session.exec(select(UserModel).where(UserModel.role == 'admin')).first()
        original_hash = admin.hashed_password
        original_must_change = admin.must_change_password
        admin.hashed_password = _hash(LEGACY_ADMIN_PASSWORD)
        admin.must_change_password = False
        session.add(admin)
        session.commit()

        monkeypatch.setattr(settings, 'ADMIN_PASSWORD', None)
        monkeypatch.setattr(settings, 'ENVIRONMENT', 'development')
        try:
            ensure_bootstrap_admin(session)
            session.refresh(admin)
            assert verify_password(LEGACY_ADMIN_PASSWORD, admin.hashed_password) is False
            assert admin.must_change_password is True
        finally:
            admin.hashed_password = original_hash
            admin.must_change_password = original_must_change
            session.add(admin)
            session.commit()

    assert client.post('/api/v1/auth/login', json={
        'email': 'admin@terraflux.ag', 'password': LEGACY_ADMIN_PASSWORD
    }).status_code == 401


def test_other_legacy_administrators_are_revoked(monkeypatch):
    """Changing ADMIN_EMAIL must not leave an older published-password admin alive."""
    from src.api.database import LEGACY_ADMIN_PASSWORD, ensure_bootstrap_admin
    from src.core.security import hash_password as _hash

    with Session(engine) as session:
        stale = UserModel(
            email=f'legacy-{uuid.uuid4().hex[:8]}@example.com',
            hashed_password=_hash(LEGACY_ADMIN_PASSWORD), role='admin', is_active=True,
        )
        session.add(stale)
        session.commit()
        session.refresh(stale)
        try:
            ensure_bootstrap_admin(session)
            session.refresh(stale)
            assert stale.is_active is False
        finally:
            session.delete(stale)
            session.commit()


def test_weak_production_password_never_replaces_the_legacy_hash(monkeypatch):
    """A rejected weak ADMIN_PASSWORD must not be written to the administrator."""
    from src.api.database import LEGACY_ADMIN_PASSWORD, ensure_bootstrap_admin
    from src.core.security import hash_password as _hash

    with Session(engine) as session:
        admin = session.exec(select(UserModel).where(UserModel.role == 'admin')).first()
        original = (admin.hashed_password, admin.is_active, admin.must_change_password)
        admin.hashed_password = _hash(LEGACY_ADMIN_PASSWORD)
        admin.is_active = True
        admin.must_change_password = False
        session.add(admin)
        session.commit()
        try:
            monkeypatch.setattr(settings, 'ADMIN_PASSWORD', 'weakpass')
            monkeypatch.setattr(settings, 'ENVIRONMENT', 'production')
            ensure_bootstrap_admin(session)
            session.refresh(admin)
            assert verify_password('weakpass', admin.hashed_password) is False
            assert admin.is_active is False
        finally:
            admin.hashed_password, admin.is_active, admin.must_change_password = original
            session.add(admin)
            session.commit()


def test_password_change_revokes_old_tokens(client, grower_headers):
    old_token = grower_headers['Authorization'].split()[1]
    me = client.get('/api/v1/auth/me', headers=grower_headers).json()

    resp = client.post('/api/v1/auth/password', headers=grower_headers, json={
        'current_password': 'growerpass123',
        'new_password': 'newgrowerpass456',
    })
    assert resp.status_code == 200, resp.text
    new_token = resp.json()['access_token']
    assert new_token != old_token

    assert client.get('/api/v1/auth/me', headers=grower_headers).status_code == 401
    assert client.get('/api/v1/auth/me', headers={'Authorization': f'Bearer {new_token}'}).status_code == 200

    assert client.post('/api/v1/auth/login', json={
        'email': me['email'], 'password': 'growerpass123'
    }).status_code == 401
    assert client.post('/api/v1/auth/login', json={
        'email': me['email'], 'password': 'newgrowerpass456'
    }).status_code == 200


def test_administrator_can_reset_a_password(client, admin_headers, grower_headers):
    me = client.get('/api/v1/auth/me', headers=grower_headers).json()
    resp = client.post(
        f"/api/v1/admin/users/{me['id']}/reset-password",
        headers=admin_headers,
        json={'new_password': 'temporarypass789'},
    )
    assert resp.status_code == 200, resp.text
    assert resp.json()['must_change_password'] is True

    login = client.post('/api/v1/auth/login', json={
        'email': me['email'], 'password': 'temporarypass789'
    })
    assert login.status_code == 200
    assert login.json()['must_change_password'] is True

    # A temporary password only unlocks the password flow, not the farm data.
    temp_headers = {'Authorization': f"Bearer {login.json()['access_token']}"}
    assert client.get('/api/v1/fields', headers=temp_headers).status_code == 403
    changed = client.post('/api/v1/auth/password', headers=temp_headers, json={
        'current_password': 'temporarypass789',
        'new_password': 'permanentpass321',
    })
    assert changed.status_code == 200
    assert client.get('/api/v1/fields', headers={
        'Authorization': f"Bearer {changed.json()['access_token']}"
    }).status_code == 200


# --------------------------------------------------------------------------------------
# P0-2: invite tokens
# --------------------------------------------------------------------------------------

def test_invite_token_is_strong_and_expiring(grower_headers, client):
    created = client.post('/api/v1/fields', headers=grower_headers,
                          json={'name': 'Token Strength Block'}).json()
    assert created['invite_token']
    assert len(created['invite_token']) >= 40          # 256 bits, URL-safe
    assert created['invite_token_expires_at'] is not None
    assert created['telegram_deep_link'].startswith('https://t.me/')

    refreshed = client.post(
        f"/api/v1/fields/{created['id']}/invite-token", headers=grower_headers
    ).json()
    assert refreshed['invite_token'] != created['invite_token']
    assert len(refreshed['invite_token']) >= 40


def test_expired_invite_token_is_rejected(client):
    token = f'expired_{uuid.uuid4().hex}'
    with Session(engine) as session:
        session.add(FieldModel(
            name='Expired Invite Block', invite_token=token,
            invite_token_expires_at=datetime.now(timezone.utc) - timedelta(minutes=5),
            farmer_chat_id='930000001',
        ))
        session.commit()

    resp = client.post('/api/v1/telegram/webhook', json={
        'update_id': uuid.uuid4().int % 10**9,
        'message': {'chat': {'id': '930000002'}, 'text': f'/start {token}'},
    })
    assert resp.status_code == 200
    assert 'expired' in resp.json()['reply'].lower()


# --------------------------------------------------------------------------------------
# P0-3: no fabricated measurements
# --------------------------------------------------------------------------------------

def test_field_without_a_probe_reports_no_data(admin_headers, client):
    field_id, _ = _make_field(with_sensor=False)
    resp = client.get(f'/api/v1/fields/{field_id}', headers=admin_headers)
    assert resp.status_code == 200
    data = resp.json()
    assert data['sensor'] is None
    assert data['data_quality'] == 'no_data'
    assert data['soil_status']['current_moisture_pct'] is None

    listed = client.get('/api/v1/fields?limit=100', headers=admin_headers).json()
    row = next(f for f in listed if f['id'] == field_id)
    assert row['sensor'] is None
    assert row['data_quality'] == 'no_data'
    assert row['soil_status']['current_moisture_pct'] is None


def test_advisory_refuses_to_run_without_a_measurement(admin_headers, client):
    field_id, _ = _make_field(with_sensor=False)
    resp = client.post(f'/api/v1/advisory/evaluate/{field_id}', headers=admin_headers)
    assert resp.status_code == 200, resp.text
    data = resp.json()
    assert data['status'] == 'no_data'
    assert data['data_quality'] == 'no_data'
    assert data['alert_id'] is None
    assert data['decision']['should_irrigate'] is False
    assert 'no current soil measurement' in data['message'].lower()

    with Session(engine) as session:
        assert session.exec(
            select(AdvisoryAlertModel).where(AdvisoryAlertModel.field_id == field_id)
        ).all() == []


def test_stale_reading_blocks_the_advisory(admin_headers, client):
    field_id, _ = _make_field()
    old = datetime.now(timezone.utc) - timedelta(hours=settings.MAX_READING_AGE_HOURS + 6)
    with Session(engine) as session:
        sensor = session.exec(select(SensorModel).where(SensorModel.field_id == field_id)).first()
        sensor.last_seen = old
        sensor.last_measurement_at = old
        session.add(sensor)
        session.commit()

    resp = client.post(f'/api/v1/advisory/evaluate/{field_id}', headers=admin_headers)
    assert resp.status_code == 200
    data = resp.json()
    assert data['status'] == 'no_data'
    assert data['data_quality'] == 'stale'
    assert 'old' in data['decision']['reason'].lower()


def test_heartbeat_uplink_never_overwrites_the_last_measurement(client, telemetry_row_count):
    """A TTN uplink without soil fields is liveness, not a reading."""
    with Session(engine) as session:
        field = FieldModel(name='Heartbeat Block', farmer_phone=_unique_phone())
        session.add(field)
        session.commit()
        session.refresh(field)
        sensor = SensorModel(
            deveui='HEARTBEAT001', field_id=field.id, last_moisture_pct=18.4,
            last_seen=datetime.now(timezone.utc) - timedelta(hours=2),
            last_reading_source='ttn',
        )
        session.add(sensor)
        session.commit()
        sensor_id = sensor.id

    rows_before = telemetry_row_count()
    resp = client.post('/api/v1/telemetry/ttn', json={
        'end_device_ids': {'dev_eui': 'HEARTBEAT001'},
        'uplink_message': {'decoded_payload': {'battery': 3.7, 'soil_temp': 19.0}},
    })
    assert resp.status_code == 200, resp.text
    assert resp.json()['status'] == 'no_measurement'
    assert resp.json()['moisture'] is None
    assert telemetry_row_count() == rows_before

    with Session(engine) as session:
        sensor = session.get(SensorModel, sensor_id)
        assert sensor.last_moisture_pct == 18.4
        assert sensor.battery_volts == 3.7
        # The legacy row's measurement time is preserved, not replaced by the heartbeat.
        assert sensor.last_measurement_at is not None
        assert sensor.last_measurement_at.replace(tzinfo=timezone.utc) < sensor.last_seen.replace(tzinfo=timezone.utc)


def test_heartbeat_does_not_refresh_a_stale_measurement(client, admin_headers, telemetry_row_count):
    """Liveness must not make an old soil reading look fresh."""
    stale_at = datetime.now(timezone.utc) - timedelta(hours=72)
    deveui = f'STALE{uuid.uuid4().hex[:9].upper()}'
    with Session(engine) as session:
        field = FieldModel(name='Stale Heartbeat Block', farmer_phone=_unique_phone())
        session.add(field)
        session.commit()
        session.refresh(field)
        sensor = SensorModel(
            deveui=deveui, field_id=field.id,
            last_moisture_pct=13.0, last_seen=stale_at, last_measurement_at=stale_at,
            last_reading_source='ttn', battery_volts=3.4,
        )
        session.add(sensor)
        session.commit()
        field_id, sensor_id = field.id, sensor.id

    before = telemetry_row_count()
    resp = client.post('/api/v1/telemetry/ttn', json={
        'end_device_ids': {'dev_eui': deveui},
        'uplink_message': {'decoded_payload': {'battery': 3.5}},
    })
    assert resp.status_code == 200
    assert resp.json()['status'] == 'no_measurement'
    assert telemetry_row_count() == before

    detail = client.get(f'/api/v1/fields/{field_id}', headers=admin_headers).json()
    assert detail['data_quality'] == 'stale'
    assert detail['soil_status']['current_moisture_pct'] is None
    assert detail['sensor']['last_moisture_pct'] is None
    assert detail['sensor']['raw_last_moisture_pct'] == 13.0
    assert detail['sensor']['has_data'] is False
    assert detail['zones'][0]['moisture_pct'] is None
    assert detail['zones'][0]['has_data'] is False
    assert client.get('/api/v1/health').json()['stale_probes'] >= 1
    with Session(engine) as session:
        sensor = session.get(SensorModel, sensor_id)
        assert sensor.last_measurement_at.replace(tzinfo=timezone.utc) == stale_at
        assert sensor.last_seen.replace(tzinfo=timezone.utc) > stale_at


def test_stale_probe_does_not_suppress_a_fresh_probe(admin_headers, client):
    field_id, _ = _make_field()
    stale_at = datetime.now(timezone.utc) - timedelta(hours=settings.MAX_READING_AGE_HOURS + 6)
    with Session(engine) as session:
        sensors = session.exec(select(SensorModel).where(SensorModel.field_id == field_id)).all()
        sensors[0].last_measurement_at = stale_at
        sensors[0].last_seen = stale_at
        sensors[0].last_moisture_pct = 5.0
        sensors[0].zone = 'A1'
        session.add(SensorModel(
            deveui=f'FRESH{uuid.uuid4().hex[:10].upper()}', field_id=field_id,
            zone='A2', last_moisture_pct=10.0,
            last_seen=datetime.now(timezone.utc),
            last_measurement_at=datetime.now(timezone.utc),
            last_reading_source='ttn',
        ))
        session.commit()

    resp = client.post(f'/api/v1/advisory/evaluate/{field_id}', headers=admin_headers)
    assert resp.status_code == 200, resp.text
    data = resp.json()
    assert data['status'] != 'no_data'
    assert data['data_quality'] in ('ok', 'simulated')
    assert data['decision']['zone'] == 'A2'


def test_measurement_without_a_timestamp_is_not_treated_as_fresh(admin_headers, client):
    field_id, _ = _make_field(with_sensor=False)
    with Session(engine) as session:
        session.add(SensorModel(
            deveui=f'NOTS{uuid.uuid4().hex[:10].upper()}', field_id=field_id,
            last_moisture_pct=12.0, last_seen=None, last_measurement_at=None,
            last_reading_source='manual',
        ))
        session.commit()
    detail = client.get(f'/api/v1/fields/{field_id}', headers=admin_headers).json()
    assert detail['data_quality'] == 'stale'
    assert detail['soil_status']['current_moisture_pct'] is None
    assert 'timestamp' in (detail['data_reason'] or '').lower()


def test_decoded_payload_without_moisture_is_not_defaulted():
    from src.ingestion.lorawan_decoder import LoRaWANDecoder
    decoded = LoRaWANDecoder.decode_ttn_webhook({
        'end_device_ids': {'dev_eui': 'HEARTBEAT002'},
        'uplink_message': {'decoded_payload': {'battery': 3.7}},
    })
    assert decoded['soil_moisture_pct'] is None
    assert decoded['soil_temp_c'] is None
    assert decoded['has_soil_measurement'] is False


# --------------------------------------------------------------------------------------
# P0-4: delivery semantics
# --------------------------------------------------------------------------------------

def test_simulated_send_is_not_reported_as_delivered(admin_headers, client):
    field_id, _ = _make_field(farmer_chat_id='940000001')
    resp = client.post(f'/api/v1/advisory/evaluate/{field_id}', headers=admin_headers)
    assert resp.status_code == 200
    dispatch = resp.json()['dispatch']
    assert dispatch['simulated'] >= 1
    assert dispatch['sent'] == 0
    assert dispatch['delivered'] is False
    assert dispatch['error'] == 'simulated_only'


def test_missing_recipient_is_a_configuration_error(admin_headers, client):
    field_id, _ = _make_field(with_sensor=True)  # phone is unique but chat id absent
    with Session(engine) as session:
        field = session.get(FieldModel, field_id)
        field.farmer_phone = ''
        session.add(field)
        session.commit()

    resp = client.post(f'/api/v1/advisory/evaluate/{field_id}', headers=admin_headers)
    assert resp.status_code == 200
    dispatch = resp.json()['dispatch']
    assert dispatch['delivered'] is False
    assert dispatch['error'] == 'no_recipient'


# --------------------------------------------------------------------------------------
# P0-5: webhooks fail closed / no default sender
# --------------------------------------------------------------------------------------

def test_empty_whatsapp_payload_is_rejected(client):
    resp = client.post('/api/v1/whatsapp/webhook', data={})
    assert resp.status_code == 400
    assert 'sender' in resp.json()['detail'].lower()


def test_ttn_fails_closed_without_a_secret(client, monkeypatch):
    monkeypatch.setattr(settings, 'TTN_WEBHOOK_SECRET', None)
    monkeypatch.setattr(settings, 'ALLOW_UNVERIFIED_WEBHOOKS', False)
    resp = client.post('/api/v1/telemetry/ttn', json={
        'end_device_ids': {'dev_eui': 'FAILCLOSED01'},
        'uplink_message': {'decoded_payload': {'soil_moisture': 20.0}},
    })
    assert resp.status_code == 503


def test_twilio_signature_is_required_when_a_token_is_configured(client, monkeypatch):
    monkeypatch.setattr(settings, 'TWILIO_AUTH_TOKEN', 'test-auth-token')
    resp = client.post('/api/v1/whatsapp/webhook', data={
        'From': '+4915123456789', 'Body': 'STATUS'
    })
    assert resp.status_code == 403


# --------------------------------------------------------------------------------------
# P0-6: orphan probe claims (also covered in test_field_crud)
# --------------------------------------------------------------------------------------

def test_orphan_probe_binding_is_admin_only(grower_headers, admin_headers, client):
    with Session(engine) as session:
        orphan = SensorModel(deveui=f'ORPHAN{uuid.uuid4().hex[:8].upper()}')
        session.add(orphan)
        session.commit()
        session.refresh(orphan)
        orphan_id = orphan.id
    target_id, _ = _make_field(with_sensor=False)

    denied = client.post(
        f'/api/v1/sensors/{orphan_id}/bind', headers=grower_headers,
        json={'field_id': target_id}
    )
    assert denied.status_code == 403

    allowed = client.post(
        f'/api/v1/sensors/{orphan_id}/bind', headers=admin_headers,
        json={'field_id': target_id}
    )
    assert allowed.status_code == 200


# --------------------------------------------------------------------------------------
# P1: idempotency, escaping, validation, operations
# --------------------------------------------------------------------------------------

def test_telegram_retry_does_not_double_book_a_watering(client):
    field_id, phone = _make_field()
    update_id = uuid.uuid4().int % 10**9
    payload = {
        'update_id': update_id,
        'message': {'chat': {'id': phone}, 'text': 'WATER 10MM'},
    }
    first = client.post('/api/v1/telegram/webhook', json=payload)
    second = client.post('/api/v1/telegram/webhook', json=payload)
    assert first.status_code == 200
    assert second.status_code == 200
    assert second.json()['status'] == 'ignored'

    with Session(engine) as session:
        events = session.exec(
            select(IrrigationEventModel).where(IrrigationEventModel.field_id == field_id)
        ).all()
        assert len(events) == 1


def test_telegram_reply_escapes_field_names(client):
    field_id, phone = _make_field(
        with_sensor=False, name='A & B <Vineyard>', farmer_chat_id='950000001'
    )
    resp = client.post('/api/v1/telegram/webhook', json={
        'update_id': uuid.uuid4().int % 10**9,
        'message': {'chat': {'id': '950000001'}, 'text': 'STATUS'},
    })
    assert resp.status_code == 200, resp.text
    sent_text = resp.json()['dispatch']['text']
    assert '&amp;' in sent_text
    assert '&lt;Vineyard&gt;' in sent_text


def test_patch_can_clear_a_pause(admin_headers, client):
    field_id, _ = _make_field()
    future = (datetime.now(timezone.utc) + timedelta(days=2)).isoformat()
    assert client.patch(f'/api/v1/fields/{field_id}', headers=admin_headers,
                        json={'paused_until': future}).status_code == 200
    assert client.get(f'/api/v1/fields/{field_id}', headers=admin_headers).json()['paused_until'] is not None

    cleared = client.patch(f'/api/v1/fields/{field_id}', headers=admin_headers,
                           json={'paused_until': None})
    assert cleared.status_code == 200
    assert 'paused_until' in cleared.json()['updated']
    assert client.get(f'/api/v1/fields/{field_id}', headers=admin_headers).json()['paused_until'] is None


def test_patch_rejects_null_for_required_attributes(admin_headers, client):
    field_id, _ = _make_field()
    for payload in ({'farmer_name': None}, {'location_name': None}, {'name': None}, {'crop_key': None}):
        resp = client.patch(f'/api/v1/fields/{field_id}', headers=admin_headers, json=payload)
        assert resp.status_code == 422, (payload, resp.text)

    cleared_phone = client.patch(
        f'/api/v1/fields/{field_id}', headers=admin_headers, json={'farmer_phone': None}
    )
    assert cleared_phone.status_code == 200
    assert client.get(f'/api/v1/fields/{field_id}', headers=admin_headers).json()['farmer_phone'] == ''


def test_simulator_works_for_a_block_without_a_chat_id(admin_headers, client):
    field_id, _ = _make_field(with_sensor=False)
    resp = client.post('/api/v1/dev/simulator/message', headers=admin_headers, json={
        'field_id': field_id, 'text': 'STATUS'
    })
    assert resp.status_code == 200, resp.text
    reply = resp.json()['reply']
    assert 'Unregistered' not in reply
    assert 'no' in reply.lower()


def test_dashboard_handles_an_empty_field_list_without_a_telemetry_request(client):
    """A clean install has no blocks; the UI must not request /fields//telemetry.

    The dashboard is static HTML, so the guard is verified at the source level: the
    browser check on a clean production install exercised the behavior itself.
    """
    page = client.get('/').text
    assert 'No blocks yet — use Farm Setup' in page
    assert 'if (!fields.length)' in page


def test_simulator_defaults_only_in_development():
    from src.core.config import AppSettings

    assert AppSettings(ENVIRONMENT='development', SIMULATOR_ENABLED=None).simulator_enabled is True
    assert AppSettings(ENVIRONMENT='staging', SIMULATOR_ENABLED=None).simulator_enabled is False
    assert AppSettings(ENVIRONMENT='production', SIMULATOR_ENABLED=None).simulator_enabled is False


def test_simulator_can_be_disabled(client, admin_headers, monkeypatch):
    field_id, _ = _make_field(with_sensor=False)
    monkeypatch.setattr(settings, 'SIMULATOR_ENABLED', False)
    resp = client.post('/api/v1/dev/simulator/message', headers=admin_headers, json={
        'field_id': field_id, 'text': 'STATUS'
    })
    assert resp.status_code == 403
    page = client.get('/').text
    assert 'simulator-panel" style="display: none;"' in page
    assert 'simulation-playground" style="display: none;"' in page
    assert client.post(
        f'/api/v1/simulation/run?field_id={field_id}', headers=admin_headers
    ).status_code == 403


def test_digest_without_a_probe_does_not_invent_zero_percent(client):
    from src.api.scheduler import DailyAdvisoryScheduler
    from src.bot.formatter import WhatsAppFormatter

    field_id, _ = _make_field(with_sensor=False)
    with Session(engine) as session:
        field = session.get(FieldModel, field_id)
        summary = DailyAdvisoryScheduler._build_digest_summary(session, field)
        assert summary['moisture_pct'] is None
        text = WhatsAppFormatter.format_digest(field, summary)
    assert 'n/a' in text
    assert '0.0%' not in text


def test_field_summary_uses_the_driest_fresh_probe(client, admin_headers):
    field_id, _ = _make_field(with_sensor=False)
    now = datetime.now(timezone.utc)
    with Session(engine) as session:
        # Insert the wet probe first: first-registered must not win over the critical one.
        session.add(SensorModel(
            deveui=f'WET{uuid.uuid4().hex[:10].upper()}', field_id=field_id, zone='A2',
            last_moisture_pct=21.0, last_seen=now, last_measurement_at=now,
            last_reading_source='ttn',
        ))
        session.add(SensorModel(
            deveui=f'DRY{uuid.uuid4().hex[:10].upper()}', field_id=field_id, zone='A1',
            last_moisture_pct=8.0, last_seen=now, last_measurement_at=now,
            last_reading_source='ttn',
        ))
        session.commit()
    detail = client.get(f'/api/v1/fields/{field_id}', headers=admin_headers).json()
    assert detail['data_quality'] in ('ok', 'simulated')
    assert detail['soil_status']['current_moisture_pct'] == 8.0
    assert detail['sensor']['zone'] == 'A1'


def test_digest_does_not_present_a_stale_reading_as_current(client):
    from src.api.scheduler import DailyAdvisoryScheduler

    field_id, _ = _make_field(with_sensor=True)
    with Session(engine) as session:
        sensor = session.exec(select(SensorModel).where(SensorModel.field_id == field_id)).first()
        old = datetime.now(timezone.utc) - timedelta(hours=72)
        sensor.last_seen = old
        sensor.last_measurement_at = old
        session.add(sensor)
        session.commit()
        field = session.get(FieldModel, field_id)
        summary = DailyAdvisoryScheduler._build_digest_summary(session, field)
    assert summary['moisture_pct'] is None


def test_telegram_only_field_is_escalated_via_telegram(admin_headers, client, monkeypatch):
    from src.api.scheduler import DailyAdvisoryScheduler

    monkeypatch.setattr(settings, 'ESCALATION_AFTER_HOURS', 6)
    monkeypatch.setattr('src.bot.telegram_client.TelegramBotClient.send_message', _sent)

    chat_id = '960000001'
    field_id, _ = _make_field(farmer_chat_id=chat_id, escalation_phone=None)
    with Session(engine) as session:
        session.add(AdvisoryAlertModel(
            field_id=field_id,
            timestamp=datetime.now(timezone.utc) - timedelta(hours=10),
            soil_moisture_pct=11.0, threshold_pct=16.6, forecast_et0_mm=5.0, forecast_rain_mm=0.0,
            recommended_depth_mm=25.0, recommended_duration_min=300,
            urgency='CRITICAL', status='PENDING', message_text='critical'
        ))
        session.commit()

    assert DailyAdvisoryScheduler.run_escalation_check() >= 1
    with Session(engine) as session:
        alert = session.exec(
            select(AdvisoryAlertModel).where(AdvisoryAlertModel.field_id == field_id)
        ).first()
        assert alert.status == 'ESCALATED'
        log = session.exec(
            select(DispatchLogModel).where(DispatchLogModel.field_id == field_id)
            .where(DispatchLogModel.channel == 'escalation')
        ).first()
        assert log is not None
        assert log.target == chat_id


def test_failed_escalation_is_retried_on_the_next_tick(monkeypatch):
    from src.api.scheduler import DailyAdvisoryScheduler

    monkeypatch.setattr(settings, 'ESCALATION_AFTER_HOURS', 6)
    statuses = iter(['failed', 'sent'])

    def _flaky(self, *args, **kwargs):
        return {'status': next(statuses)}

    monkeypatch.setattr('src.bot.twilio_client.TwilioWhatsAppClient.send_message', _flaky)
    field_id, _ = _make_field(with_sensor=True, escalation_phone='+4997770001')
    with Session(engine) as session:
        session.add(AdvisoryAlertModel(
            field_id=field_id,
            timestamp=datetime.now(timezone.utc) - timedelta(hours=10),
            soil_moisture_pct=11.0, threshold_pct=16.6, forecast_et0_mm=5.0, forecast_rain_mm=0.0,
            recommended_depth_mm=25.0, recommended_duration_min=300,
            urgency='CRITICAL', status='PENDING', message_text='critical'
        ))
        session.commit()

    assert DailyAdvisoryScheduler.run_escalation_check() == 0
    with Session(engine) as session:
        alert = session.exec(
            select(AdvisoryAlertModel).where(AdvisoryAlertModel.field_id == field_id)
        ).first()
        assert alert.status == 'PENDING'

    assert DailyAdvisoryScheduler.run_escalation_check() >= 1
    with Session(engine) as session:
        alert = session.exec(
            select(AdvisoryAlertModel).where(AdvisoryAlertModel.field_id == field_id)
        ).first()
        assert alert.status == 'ESCALATED'


def test_meta_webhook_verifies_x_hub_signature(client, monkeypatch):
    import hashlib
    import hmac
    import json

    monkeypatch.setattr(settings, 'META_APP_SECRET', 'meta-app-secret')
    sender = _unique_phone().lstrip('+')
    # Fields are normally stored in E.164 with a leading '+'; Meta sends digits only.
    _make_field(with_sensor=False, farmer_phone='+' + sender)
    payload = {
        'entry': [{'changes': [{'value': {
            'messages': [{'from': sender, 'text': {'body': 'STATUS'}}]
        }}]}]
    }
    raw = json.dumps(payload).encode()

    unsigned = client.post('/api/v1/whatsapp/webhook', json=payload)
    assert unsigned.status_code == 403

    signature = 'sha256=' + hmac.new(b'meta-app-secret', raw, hashlib.sha256).hexdigest()
    signed = client.post(
        '/api/v1/whatsapp/webhook',
        content=raw,
        headers={'Content-Type': 'application/json', 'X-Hub-Signature-256': signature},
    )
    assert signed.status_code == 200, signed.text
    assert 'Unregistered' not in signed.json()['reply']


def test_invite_expiry_is_serialised_as_utc(admin_headers, client):
    field_id, _ = _make_field(with_sensor=False)
    issued = client.post(f'/api/v1/fields/{field_id}/invite-token', headers=admin_headers)
    assert issued.status_code == 200
    expiry = client.get(f'/api/v1/fields/{field_id}', headers=admin_headers).json()['invite_token_expires_at']
    assert expiry.endswith('Z')
    assert issued.json()['invite_token_expires_at'].endswith('Z')


def test_request_bounds_are_enforced(admin_headers, client):
    assert client.post('/api/v1/simulation/run?field_id=1&days=0',
                       headers=admin_headers).status_code == 422
    assert client.post('/api/v1/simulation/run?field_id=1&days=500',
                       headers=admin_headers).status_code == 422
    assert client.post('/api/v1/fields', headers=admin_headers,
                       json={'name': 'Zero Area', 'area_ha': 0}).status_code == 422
    assert client.post('/api/v1/fields', headers=admin_headers,
                       json={'name': 'Bad Timezone', 'timezone': 'Mars/Olympus'}).status_code == 400


def test_simulation_persist_refuses_a_physical_probe(admin_headers, client):
    field_id, _ = _make_field()
    resp = client.post(
        f'/api/v1/simulation/run?field_id={field_id}&days=3&persist=true',
        headers=admin_headers,
    )
    assert resp.status_code == 409
    assert 'physical probe' in resp.json()['detail'].lower()


def test_history_totals_are_not_capped_by_the_page_size(admin_headers, client):
    field_id, _ = _make_field()
    with Session(engine) as session:
        for _ in range(3):
            session.add(IrrigationEventModel(
                field_id=field_id, depth_applied_mm=10.0, duration_minutes=60,
                source='manual_ui'
            ))
        session.commit()

    resp = client.get(f'/api/v1/fields/{field_id}/history?limit=1', headers=admin_headers)
    assert resp.status_code == 200
    summary = resp.json()['summary']
    assert summary['irrigations'] == 3
    assert summary['applied_net_depth_mm'] == 30.0
    assert len(resp.json()['irrigations']) == 1


def test_metrics_and_health_expose_operational_state(admin_headers, client):
    field_id, _ = _make_field()
    client.post(f'/api/v1/advisory/evaluate/{field_id}', headers=admin_headers)

    metrics = client.get('/metrics')
    assert metrics.status_code == 200
    assert 'terraflux_advisory_total' in metrics.text

    health = client.get('/healthz').json()
    assert 'delivery_configured' in health
    assert 'stale_probes' in health


def test_privacy_export_contains_the_accounts_own_data(client):
    email = f'privacy_{uuid.uuid4().hex[:8]}@terraflux.ag'
    token = client.post('/api/v1/auth/register', json={
        'email': email, 'password': 'privacy1234'
    }).json()['access_token']
    headers = {'Authorization': f'Bearer {token}'}
    created = client.post('/api/v1/fields', headers=headers,
                          json={'name': 'Privacy Export Block'}).json()

    export = client.get('/api/v1/privacy/export', headers=headers)
    assert export.status_code == 200
    data = export.json()
    assert data['account']['email'] == email
    assert any(f['id'] == created['id'] for f in data['fields'])


def test_privacy_erasure_removes_the_account(client):
    email = f'erase_{uuid.uuid4().hex[:8]}@terraflux.ag'
    token = client.post('/api/v1/auth/register', json={
        'email': email, 'password': 'erasepass123'
    }).json()['access_token']
    headers = {'Authorization': f'Bearer {token}'}
    field = client.post('/api/v1/fields', headers=headers,
                        json={'name': 'Erasure Block'}).json()

    resp = client.request('DELETE', '/api/v1/privacy/account', headers=headers,
                          json={'password': 'erasepass123'})
    assert resp.status_code == 200
    assert resp.json()['deleted']['fields'] == 1

    assert client.post('/api/v1/auth/login', json={
        'email': email, 'password': 'erasepass123'
    }).status_code == 401
    with Session(engine) as session:
        assert session.get(FieldModel, field['id']) is None
        assert session.exec(select(UserModel).where(UserModel.email == email)).first() is None


def test_simulated_digest_is_not_reported_as_sent(client):
    from src.api.scheduler import DailyAdvisoryScheduler
    from zoneinfo import ZoneInfo

    tz = ZoneInfo('Europe/Berlin')
    now_local = datetime.now(tz)
    field_id, phone = _make_field(
        with_sensor=True, farmer_phone='+4991112223',
        digest_enabled=True, digest_day=now_local.weekday(), digest_hour=now_local.hour,
    )
    sent = DailyAdvisoryScheduler.run_weekly_digest()
    assert sent == 0

    with Session(engine) as session:
        log = session.exec(
            select(DispatchLogModel)
            .where(DispatchLogModel.field_id == field_id)
            .where(DispatchLogModel.channel == 'digest')
        ).first()
        assert log is not None
        assert log.status in ('simulated', 'failed')
