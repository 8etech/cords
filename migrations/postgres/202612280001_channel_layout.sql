-- Additive. The schema 22/23 action-reader gate remains independent.
CREATE TABLE channel_layout (
    singleton BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (singleton),
    document TEXT NOT NULL
);
INSERT INTO channel_layout(document) VALUES ('{"revision":0,"manage":false,"groups":[],"loose":[]}');
