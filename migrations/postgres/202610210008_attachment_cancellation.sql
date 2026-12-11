ALTER TABLE attachment_reservations ADD COLUMN cancelled BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE attachment_reservations ADD CONSTRAINT cancelled_attachment_is_unassociated
    CHECK (NOT cancelled OR associated_at IS NULL);
