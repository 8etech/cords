-- Preserve channel FKs and share upload quotas across both route kinds.
ALTER TABLE attachment_reservations
    ADD COLUMN direct_id TEXT REFERENCES direct_pairs(id),
    ADD COLUMN direct_frame BIGINT,
    ALTER COLUMN route_id DROP NOT NULL,
    ADD CONSTRAINT attachment_route_owner CHECK (
      (route_id IS NOT NULL AND direct_id IS NULL AND direct_frame IS NULL)
      OR (direct_id IS NOT NULL AND route_id IS NULL AND event_sequence IS NULL
          AND ((associated_at IS NULL AND direct_frame IS NULL)
               OR (associated_at IS NOT NULL AND direct_frame IS NOT NULL AND direct_frame > 0)))
    );
CREATE INDEX direct_attachment_lookup ON attachment_reservations(direct_id,direct_frame)
    WHERE direct_id IS NOT NULL;
