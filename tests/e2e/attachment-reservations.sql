-- Run after the PostgreSQL migrations in a disposable acceptance database.
BEGIN;
INSERT INTO device_contacts VALUES ('attachment-test-device', 'attachment-test-account', '{}');
INSERT INTO memberships (device_id, credential) VALUES ('attachment-test-device', '{}');
INSERT INTO channels (id, name, creator) VALUES
    ('attachment-test-route', 'attachment test', 'attachment-test-device'),
    ('attachment-other-route', 'other route', 'attachment-test-device');
INSERT INTO route_events VALUES ('attachment-test-route', 1, 'attachment-test-event', '{}', 10);

INSERT INTO attachment_reservations
    (object_id, upload_id, route_id, uploader_device_id, format, ciphertext_len, created_at, expires_at)
VALUES ('00000000-0000-0000-0000-000000000001', '00000000-0000-0000-0000-000000000002',
        'attachment-test-route', 'attachment-test-device', 1, 16, 10, 20);

DO $$
BEGIN
    BEGIN
        UPDATE attachment_reservations SET ciphertext_len = 262161;
        RAISE EXCEPTION 'accepted an impossible chunk layout';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    BEGIN
        UPDATE attachment_reservations SET associated_at = 12, event_sequence = 1;
        RAISE EXCEPTION 'associated an unsealed reservation';
    EXCEPTION WHEN check_violation THEN NULL;
    END;
    BEGIN
        UPDATE attachment_reservations SET route_id = 'attachment-other-route',
            sealed_at = 11, associated_at = 12, event_sequence = 1;
        RAISE EXCEPTION 'associated an event from a different route';
    EXCEPTION WHEN foreign_key_violation THEN NULL;
    END;
END $$;

UPDATE attachment_reservations SET sealed_at = 11, associated_at = 12, event_sequence = 1;
DELETE FROM route_events WHERE route_id = 'attachment-test-route' AND sequence = 1;
DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM attachment_reservations
        WHERE route_id = 'attachment-test-route' AND event_sequence IS NULL AND associated_at = 12
    ) THEN
        RAISE EXCEPTION 'retention erased prior association state';
    END IF;
END $$;
ROLLBACK;
SELECT 'attachment reservation constraints passed' AS result;
