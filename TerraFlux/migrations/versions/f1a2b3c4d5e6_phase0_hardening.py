"""phase 0 hardening: expiring invites, password lifecycle, liveness and audit trail

Revision ID: f1a2b3c4d5e6
Revises: ccc09e66f702
Create Date: 2026-12-02 23:55:00.000000+00:00

The API also performs these additions at startup for existing SQLite deployments
(``src/api/database.py``); this revision makes a fresh Alembic-managed database - and a
PostgreSQL deployment - match the models without relying on that path.
"""
from typing import Sequence, Union

from alembic import op
import sqlalchemy as sa


revision: str = 'f1a2b3c4d5e6'
down_revision: Union[str, None] = 'ccc09e66f702'
branch_labels: Union[str, Sequence[str], None] = None
depends_on: Union[str, Sequence[str], None] = None


def _columns(table: str) -> set:
    return {c['name'] for c in sa.inspect(op.get_bind()).get_columns(table)}


def _tables() -> set:
    return set(sa.inspect(op.get_bind()).get_table_names())


def _indexes(table: str) -> dict:
    return {i['name']: i for i in sa.inspect(op.get_bind()).get_indexes(table)}


def upgrade() -> None:
    tables = _tables()

    # --- fields -----------------------------------------------------------------
    field_columns = _columns('fields')
    if 'invite_token' in field_columns:
        with op.batch_alter_table('fields') as batch_op:
            batch_op.alter_column('invite_token', existing_type=sa.String(),
                                  nullable=True)
        # Old links used 8 hexadecimal characters. They cannot be upgraded to 256 bits
        # in place, so they are revoked; administrators rotate a fresh link per block.
        op.execute('UPDATE fields SET invite_token = NULL')

    with op.batch_alter_table('fields') as batch_op:
        if 'invite_token_expires_at' not in field_columns:
            batch_op.add_column(sa.Column('invite_token_expires_at', sa.DateTime(),
                                          nullable=True))
        if 'invite_token_used_at' not in field_columns:
            batch_op.add_column(sa.Column('invite_token_used_at', sa.DateTime(),
                                          nullable=True))

    indexes = _indexes('fields')
    if 'ix_field_invite_token' in indexes:
        op.drop_index('ix_field_invite_token', table_name='fields')
    if 'ix_fields_invite_token' in indexes:
        op.drop_index('ix_fields_invite_token', table_name='fields')
    op.create_index('ix_fields_invite_token', 'fields', ['invite_token'], unique=True)

    # --- users ------------------------------------------------------------------
    user_columns = _columns('users')
    with op.batch_alter_table('users') as batch_op:
        if 'must_change_password' not in user_columns:
            batch_op.add_column(sa.Column('must_change_password', sa.Boolean(),
                                          nullable=False, server_default=sa.false()))
        if 'last_login_at' not in user_columns:
            batch_op.add_column(sa.Column('last_login_at', sa.DateTime(), nullable=True))

    # --- sensors ----------------------------------------------------------------
    sensor_columns = _columns('sensors')
    with op.batch_alter_table('sensors') as batch_op:
        if 'last_reading_source' not in sensor_columns:
            batch_op.add_column(sa.Column('last_reading_source', sa.String(),
                                          nullable=True))
        # A liveness-only uplink must be storable without fake measurements.
        for column, type_ in (
            ('last_moisture_pct', sa.Float()),
            ('last_temp_c', sa.Float()),
            ('battery_volts', sa.Float()),
            ('last_seen', sa.DateTime()),
        ):
            if column in sensor_columns:
                batch_op.alter_column(column, existing_type=type_, nullable=True)

    # --- new tables -------------------------------------------------------------
    if 'processed_updates' not in tables:
        op.create_table(
            'processed_updates',
            sa.Column('id', sa.Integer(), nullable=False),
            sa.Column('channel', sa.String(), nullable=False),
            sa.Column('update_key', sa.String(), nullable=False),
            sa.Column('received_at', sa.DateTime(), nullable=False),
            sa.PrimaryKeyConstraint('id'),
            sa.UniqueConstraint('channel', 'update_key', name='uq_processed_update'),
        )
        op.create_index('ix_processed_updates_channel', 'processed_updates', ['channel'])
        op.create_index('ix_processed_updates_update_key', 'processed_updates', ['update_key'])
        op.create_index('ix_processed_updates_received_at', 'processed_updates', ['received_at'])

    if 'audit_logs' not in tables:
        op.create_table(
            'audit_logs',
            sa.Column('id', sa.Integer(), nullable=False),
            sa.Column('action', sa.String(), nullable=False),
            sa.Column('actor', sa.String(), nullable=True),
            sa.Column('field_id', sa.Integer(), nullable=True),
            sa.Column('detail', sa.String(), nullable=True),
            sa.Column('created_at', sa.DateTime(), nullable=False),
            sa.ForeignKeyConstraint(['field_id'], ['fields.id']),
            sa.PrimaryKeyConstraint('id'),
        )
        op.create_index('ix_audit_logs_action', 'audit_logs', ['action'])
        op.create_index('ix_audit_logs_actor', 'audit_logs', ['actor'])
        op.create_index('ix_audit_logs_field_id', 'audit_logs', ['field_id'])
        op.create_index('ix_audit_logs_created_at', 'audit_logs', ['created_at'])


def downgrade() -> None:
    tables = _tables()
    if 'audit_logs' in tables:
        op.drop_table('audit_logs')
    if 'processed_updates' in tables:
        op.drop_table('processed_updates')

    with op.batch_alter_table('sensors') as batch_op:
        batch_op.drop_column('last_reading_source')

    with op.batch_alter_table('users') as batch_op:
        batch_op.drop_column('last_login_at')
        batch_op.drop_column('must_change_password')

    indexes = _indexes('fields')
    if 'ix_fields_invite_token' in indexes:
        op.drop_index('ix_fields_invite_token', table_name='fields')
    # The upgrade revoked the old links by setting NULL; a downgrade must still be
    # able to restore NOT NULL, so give each block a deterministic placeholder.
    op.execute("UPDATE fields SET invite_token = 'revoked_' || id WHERE invite_token IS NULL")
    with op.batch_alter_table('fields') as batch_op:
        batch_op.drop_column('invite_token_used_at')
        batch_op.drop_column('invite_token_expires_at')
        batch_op.alter_column('invite_token', existing_type=sa.String(), nullable=False)
    op.create_index('ix_fields_invite_token', 'fields', ['invite_token'], unique=False)
