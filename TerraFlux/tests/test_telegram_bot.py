import pytest
from fastapi.testclient import TestClient
from sqlmodel import Session

from src.api.database import engine
from src.api.main import app
from src.bot.telegram_client import TelegramBotClient
from src.core.config import settings
from src.core.models import AdvisoryAlertModel, FieldModel


@pytest.fixture
def client():
    return TestClient(app)


def _field_with_pending_advisory():
    """A dedicated block so the duplicate guard never collides with other tests."""
    with Session(engine) as session:
        field = FieldModel(
            name='Telegram Callback Block', crop_key='grapevine', growth_stage='mid_season',
            soil_key='sandy_loam', farmer_phone='+4991000001', farmer_chat_id='910000001'
        )
        session.add(field)
        session.commit()
        session.refresh(field)
        session.add(AdvisoryAlertModel(
            field_id=field.id, soil_moisture_pct=15.0, threshold_pct=16.6,
            forecast_et0_mm=4.8, forecast_rain_mm=0.0,
            recommended_depth_mm=12.0, recommended_gross_mm=13.5,
            recommended_duration_min=144, status='PENDING', message_text='test advisory'
        ))
        session.commit()
        return field.farmer_chat_id

def test_telegram_client_mock_dispatch():
    """Verify TelegramBotClient operates safely without real credentials in sandbox."""
    client = TelegramBotClient(token=None)
    res = client.send_message("123456789", "Test Advisory Message", reply_markup={"inline_keyboard": []})
    assert res["status"] == "simulated"
    assert res["mock"] is True
    assert res["chat_id"] == "123456789"

    cb_res = client.answer_callback_query("query_123", text="Acknowledged")
    assert cb_res["status"] == "simulated"

def test_telegram_webhook_incoming_message(client, demo_chat_id):
    """Verify standard message handling via /api/v1/telegram/webhook."""
    payload = {
        "update_id": 1001,
        "message": {
            "message_id": 501,
            "chat": {"id": demo_chat_id},
            "from": {"id": demo_chat_id, "first_name": "Stefan"},
            "text": "STATUS"
        }
    }
    response = client.post("/api/v1/telegram/webhook", json=payload)
    assert response.status_code == 200
    data = response.json()
    assert data["status"] == "ok"
    assert data["type"] == "message"
    assert "Live Status" in data["reply"]

def test_telegram_webhook_incoming_callback_done(client):
    """Verify inline button callback query handling (e.g. DONE button pressed)."""
    chat_id = _field_with_pending_advisory()
    payload = {
        "update_id": 1002,
        "callback_query": {
            "id": "cb_query_999",
            "from": {"id": chat_id, "first_name": "Stefan"},
            "message": {
                "message_id": 502,
                "chat": {"id": chat_id}
            },
            "data": "DONE"
        }
    }
    response = client.post("/api/v1/telegram/webhook", json=payload)
    assert response.status_code == 200
    data = response.json()
    assert data["status"] == "ok"
    assert data["type"] == "callback_query"
    assert data["action"] == "DONE"
    assert "Logged" in data["reply"]
    assert "12.0mm" in data["reply"]

def test_telegram_webhook_secret_token_auth(client, demo_chat_id):
    """Verify secret token authentication header verification."""
    original_secret = settings.TELEGRAM_WEBHOOK_SECRET
    original_enforce = settings.ENFORCE_WEBHOOK_AUTH
    try:
        settings.TELEGRAM_WEBHOOK_SECRET = "secret-telegram-token-456"
        settings.ENFORCE_WEBHOOK_AUTH = True

        payload = {
            "update_id": 1003,
            "message": {
                "chat": {"id": demo_chat_id},
                "text": "HELP"
            }
        }

        # 1. Reject without token
        resp_unauth = client.post("/api/v1/telegram/webhook", json=payload)
        assert resp_unauth.status_code == 401

        # 2. Reject with invalid token
        resp_bad = client.post(
            "/api/v1/telegram/webhook",
            json=payload,
            headers={"X-Telegram-Bot-Api-Secret-Token": "wrong-token"}
        )
        assert resp_bad.status_code == 401

        # 3. Accept with valid token
        resp_ok = client.post(
            "/api/v1/telegram/webhook",
            json=payload,
            headers={"X-Telegram-Bot-Api-Secret-Token": "secret-telegram-token-456"}
        )
        assert resp_ok.status_code == 200
        assert "Commands" in resp_ok.json()["reply"]
    finally:
        settings.TELEGRAM_WEBHOOK_SECRET = original_secret
        settings.ENFORCE_WEBHOOK_AUTH = original_enforce
