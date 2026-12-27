-- Additive until an operator explicitly activates action-aware history.
ALTER TABLE cords_schema_metadata
    ADD COLUMN action_readers_required BOOLEAN NOT NULL DEFAULT FALSE;
