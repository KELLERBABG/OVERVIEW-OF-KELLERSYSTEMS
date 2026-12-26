"""telemetry readings may omit temperature and battery

Revision ID: a9b8c7d6e5f4
Revises: f1a2b3c4d5e6
Create Date: 2026-12-03 00:05:00.000000+00:00

A LoRaWAN frame can carry soil moisture without temperature or battery. The decoder no
longer fabricates defaults for those channels, so the columns must accept NULL.
"""
from typing import Sequence, Union

from alembic import op
import sqlalchemy as sa


revision: str = 'a9b8c7d6e5f4'
down_revision: Union[str, None] = 'f1a2b3c4d5e6'
branch_labels: Union[str, Sequence[str], None] = None
depends_on: Union[str, Sequence[str], None] = None


def upgrade() -> None:
    with op.batch_alter_table('telemetry_readings') as batch_op:
        batch_op.alter_column('soil_temp_c', existing_type=sa.Float(), nullable=True)
        batch_op.alter_column('battery_volts', existing_type=sa.Float(), nullable=True)


def downgrade() -> None:
    # Existing rows may legitimately hold NULL; coerce them before restoring NOT NULL.
    op.execute('UPDATE telemetry_readings SET soil_temp_c = 0 WHERE soil_temp_c IS NULL')
    op.execute('UPDATE telemetry_readings SET battery_volts = 0 WHERE battery_volts IS NULL')
    with op.batch_alter_table('telemetry_readings') as batch_op:
        batch_op.alter_column('soil_temp_c', existing_type=sa.Float(), nullable=False)
        batch_op.alter_column('battery_volts', existing_type=sa.Float(), nullable=False)
