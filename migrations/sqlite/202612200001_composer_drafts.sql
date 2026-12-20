CREATE TABLE composer_drafts (
    server_id TEXT NOT NULL,
    route_id TEXT NOT NULL,
    revision TEXT NOT NULL,
    sealed BLOB NOT NULL,
    PRIMARY KEY (server_id, route_id)
);
