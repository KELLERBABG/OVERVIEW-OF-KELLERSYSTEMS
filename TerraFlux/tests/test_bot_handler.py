"""Regression tests for the two-way command handler (TASK-03 contract).

Covered:
  - A repeated DONE must never book the same watering twice.
  - Only a PENDING recommendation can be consumed; an ACCEPTED one is never replayed.
  - Zone-scoped confirmations are deduplicated per zone, not per block.
  - The explicit WATER command is not throttled by the duplicate guard.
"""
import uuid
from datetime import datetime, timedelta, timezone

from sqlmodel import Session, select

from src.api.database import engine
from src.core.models import AdvisoryAlertModel, FieldModel, IrrigationEventModel, SensorModel


def _make_field(zone: str = None) -> tuple:
    """Create a dedicated block with a unique phone number for one test."""
    phone = f'+49{uuid.uuid4().int % 10**9:09d}'
    with Session(engine) as session:
        field = FieldModel(
            name=f'Handler Block {uuid.uuid4().hex[:6]}',
            crop_key='grapevine', growth_stage='mid_season', soil_key='sandy_loam',
            farmer_phone=phone, area_ha=2.0
        )
        session.add(field)
        session.commit()
        session.refresh(field)
        session.add(SensorModel(
            deveui=f'HANDLER{uuid.uuid4().hex[:10].upper()}',
            field_id=field.id, zone=zone, last_moisture_pct=15.0, is_simulated=True
        ))
        session.commit()
        return field.id, phone


def _add_alert(field_id: int, depth: float = 12.0, zone: str = None,
               status: str = 'PENDING', hours_ago: float = 0.0) -> int:
    with Session(engine) as session:
        alert = AdvisoryAlertModel(
            field_id=field_id,
            timestamp=datetime.now(timezone.utc) - timedelta(hours=hours_ago),
            soil_moisture_pct=15.0, threshold_pct=16.6,
            forecast_et0_mm=4.8, forecast_rain_mm=0.0,
            recommended_depth_mm=depth,
            recommended_gross_mm=round(depth / 0.9, 1),
            recommended_duration_min=120,
            zone=zone,
            status=status,
            message_text='test advisory'
        )
        session.add(alert)
        session.commit()
        session.refresh(alert)
        return alert.id


def _events(field_id: int):
    with Session(engine) as session:
        return session.exec(
            select(IrrigationEventModel)
            .where(IrrigationEventModel.field_id == field_id)
            .order_by(IrrigationEventModel.timestamp)
        ).all()


def _post(client, phone: str, body: str) -> str:
    resp = client.post('/api/v1/whatsapp/webhook', data={'From': phone, 'Body': body})
    assert resp.status_code == 200, resp.text
    return resp.json()['reply']


def test_done_confirms_a_pending_advisory_only_once(client):
    field_id, phone = _make_field()
    alert_id = _add_alert(field_id, depth=12.0)

    first = _post(client, phone, 'DONE')
    assert 'Logged' in first
    assert '12.0mm' in first

    second = _post(client, phone, 'DONE')
    assert 'Already recorded' in second
    assert '12.0mm' in second

    events = _events(field_id)
    assert len(events) == 1
    assert events[0].depth_applied_mm == 12.0
    assert events[0].source == 'whatsapp_reply'

    with Session(engine) as session:
        alert = session.get(AdvisoryAlertModel, alert_id)
        assert alert.status == 'ACCEPTED'


def test_manual_done_is_logged_once_within_the_dedup_window(client):
    field_id, phone = _make_field()

    first = _post(client, phone, 'DONE')
    assert 'Logged' in first

    second = _post(client, phone, 'DONE')
    assert 'Already recorded' in second

    events = _events(field_id)
    assert len(events) == 1
    # Documented manual fallback depth when no advisory is pending
    assert events[0].depth_applied_mm == 10.0


def test_accepted_advisory_is_never_replayed(client):
    field_id, phone = _make_field()
    _add_alert(field_id, depth=15.0, status='ACCEPTED')

    reply = _post(client, phone, 'DONE')
    assert 'Already recorded' in reply
    assert '15.0mm' in reply
    assert _events(field_id) == []


def test_zone_confirmations_are_deduplicated_per_zone(client):
    field_id, phone = _make_field(zone='A1')
    _add_alert(field_id, depth=8.0, zone='A1')
    _add_alert(field_id, depth=9.0, zone='A2')

    first = _post(client, phone, f'DONE|{field_id}|A1')
    assert 'Logged' in first
    assert '8.0mm' in first

    duplicate = _post(client, phone, f'DONE|{field_id}|A1')
    assert 'Already recorded' in duplicate
    assert 'zone A1' in duplicate

    # The second zone is a separate watering and must still be accepted.
    other_zone = _post(client, phone, f'DONE|{field_id}|A2')
    assert 'Logged' in other_zone
    assert '9.0mm' in other_zone

    events = _events(field_id)
    assert len(events) == 2
    assert {e.zone for e in events} == {'A1', 'A2'}


def test_plain_done_adopts_the_advisory_zone(client):
    field_id, phone = _make_field(zone='A1')
    _add_alert(field_id, depth=9.0, zone='A1')

    reply = _post(client, phone, 'DONE')
    assert 'Logged' in reply

    events = _events(field_id)
    assert len(events) == 1
    assert events[0].zone == 'A1'


def test_explicit_water_command_bypasses_the_duplicate_guard(client):
    field_id, phone = _make_field()

    _post(client, phone, 'DONE')
    reply = _post(client, phone, 'WATER 15MM')
    assert '13.5mm' in reply  # 15 mm gross at 90 % efficiency

    events = _events(field_id)
    assert len(events) == 2
    assert events[-1].source == 'whatsapp_custom_command'
    assert events[-1].depth_applied_mm == 13.5
