CREATE TABLE attachment_staging (
    server_id TEXT NOT NULL,
    object_id TEXT NOT NULL,
    sealed_metadata BLOB NOT NULL,
    PRIMARY KEY (server_id, object_id)
);

CREATE TABLE attachment_staged_chunks (
    server_id TEXT NOT NULL,
    object_id TEXT NOT NULL,
    chunk_index INTEGER NOT NULL CHECK (chunk_index BETWEEN 0 AND 399),
    ciphertext BLOB NOT NULL CHECK (length(ciphertext) BETWEEN 16 AND 262160),
    PRIMARY KEY (server_id, object_id, chunk_index),
    FOREIGN KEY (server_id, object_id) REFERENCES attachment_staging(server_id, object_id)
        ON DELETE CASCADE
);
