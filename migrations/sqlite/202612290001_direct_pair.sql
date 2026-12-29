-- New SQLx migration fences previous migration sets. No route or contact metadata.
ALTER TABLE client_state ADD COLUMN direct_reader INTEGER NOT NULL DEFAULT 0 CHECK (direct_reader IN (0,1));
