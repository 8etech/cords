-- ADR 0024 development courier. No foreign-key cascades from channels.
CREATE TABLE direct_pairs (
    id TEXT PRIMARY KEY,
    a TEXT NOT NULL,
    b TEXT NOT NULL,
    scope TEXT NOT NULL,
    frames TEXT NOT NULL CHECK (octet_length(frames) <= 4194304),
    CHECK (a <> b),
    UNIQUE (a,b)
);
CREATE INDEX direct_pairs_recipient ON direct_pairs(b);
