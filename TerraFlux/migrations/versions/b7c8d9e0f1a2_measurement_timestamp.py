"""separate the last measurement time from the last uplink

Revision ID: b7c8d9e0f1a2
Revises: a9b8c7d6e5f4
Create Date: 2026-12-03 00:45:00.000000+00:00

A battery-only heartbeat must not make an old soil reading look fresh. `last_seen`
remains the last contact of any kind; `last_measurement_at` records the last uplink
that actually carried a soil measurement and is what data-freshness checks use.
"""
from typing import Sequence, Union

from alembic import op
import sqlalchemy as sa


revision: str = 'b7c8d9e0f1a2'
down_revision: Union[str, None] = 'a9b8c7d6e5f4'
branch_labels: Union[str, Sequence[str], None] = None
depends_on: Union[str, Sequence[str], None] = None


def upgrade() -> None:
    columns = {c['name'] for c in sa.inspect(op.get_bind()).get_columns('sensors')}
    if 'last_measurement_at' not in columns:
        with op.batch_alter_table('sensors') as batch_op:
            batch_op.add_column(sa.Column('last_measurement_at', sa.DateTime(), nullable=True))
    # Existing readings were timestamped by last_seen before this column existed, but
    # a heartbeat may already have advanced last_seen. Prefer the newest telemetry row
    # (the durable evidence of an actual measurement), then fall back to last_seen.
    op.execute(
        'UPDATE sensors SET last_measurement_at = COALESCE('
        '(SELECT MAX(timestamp) FROM telemetry_readings '
        ' WHERE telemetry_readings.sensor_id = sensors.id), last_seen) '
        'WHERE last_measurement_at IS NULL AND last_moisture_pct IS NOT NULL'
    )


def downgrade() -> None:
    with op.batch_alter_table('sensors') as batch_op:
        batch_op.drop_column('last_measurement_at')
