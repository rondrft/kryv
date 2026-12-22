-- The first builds created version 1 without these two tables. Every other vault has them already.
CREATE TABLE IF NOT EXISTS env_file_state (
    env_file_id BLOB NOT NULL REFERENCES env_file (id) ON DELETE CASCADE,
    device_id BLOB NOT NULL,
    payload BLOB NOT NULL,
    written_at INTEGER NOT NULL,
    PRIMARY KEY (env_file_id, device_id)
);

CREATE TABLE IF NOT EXISTS scan_root (
    id BLOB PRIMARY KEY,
    payload BLOB NOT NULL
);
