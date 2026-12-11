-- Attachment bytes live in the blob store. The relay records only the
-- transfer identity, quota accounting fields and accepted event association.
CREATE TABLE attachment_reservations (
    object_id UUID PRIMARY KEY CHECK (object_id <> '00000000-0000-0000-0000-000000000000'),
    upload_id UUID NOT NULL CHECK (upload_id <> '00000000-0000-0000-0000-000000000000'),
    route_id TEXT NOT NULL REFERENCES channels(id),
    uploader_device_id TEXT NOT NULL REFERENCES memberships(device_id),
    format SMALLINT NOT NULL CHECK (format = 1),
    ciphertext_len BIGINT NOT NULL CHECK (
        ciphertext_len BETWEEN 16 AND 104864000
        AND (ciphertext_len = 16 OR ciphertext_len % 262160 = 0 OR ciphertext_len % 262160 > 16)
    ),
    created_at BIGINT NOT NULL CHECK (created_at >= 0),
    expires_at BIGINT NOT NULL CHECK (expires_at > created_at),
    sealed_at BIGINT,
    event_sequence BIGINT,
    associated_at BIGINT,
    UNIQUE (uploader_device_id, upload_id),
    FOREIGN KEY (route_id, event_sequence) REFERENCES route_events(route_id, sequence)
        ON DELETE SET NULL (event_sequence),
    CHECK (sealed_at IS NULL OR sealed_at >= created_at),
    CHECK (event_sequence IS NULL OR associated_at IS NOT NULL),
    CHECK (associated_at IS NULL OR (sealed_at IS NOT NULL AND associated_at >= sealed_at))
);

CREATE INDEX attachment_unassociated_expiration
    ON attachment_reservations (expires_at) WHERE associated_at IS NULL;

CREATE INDEX attachment_event_association
    ON attachment_reservations (route_id, event_sequence) WHERE event_sequence IS NOT NULL;
