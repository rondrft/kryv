CREATE TABLE vault_header (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    format_version INTEGER NOT NULL,
    kdf_params BLOB NOT NULL,
    wrapped_vk BLOB NOT NULL,
    recovery_wrapped_vk BLOB NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE project (
    id BLOB PRIMARY KEY,
    remote_idx BLOB,
    root_commit_idx BLOB,
    payload BLOB NOT NULL,
    rev INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX project_remote ON project (remote_idx);
CREATE INDEX project_root ON project (root_commit_idx);

CREATE TABLE env_file (
    id BLOB PRIMARY KEY,
    project_id BLOB NOT NULL REFERENCES project (id) ON DELETE CASCADE,
    payload BLOB NOT NULL,
    rev INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX env_file_project ON env_file (project_id);

CREATE TABLE variable (
    id BLOB PRIMARY KEY,
    env_file_id BLOB NOT NULL REFERENCES env_file (id) ON DELETE CASCADE,
    payload BLOB NOT NULL,
    rev INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX variable_env_file ON variable (env_file_id);

CREATE TABLE variable_version (
    id BLOB PRIMARY KEY,
    variable_id BLOB NOT NULL REFERENCES variable (id) ON DELETE CASCADE,
    payload BLOB NOT NULL,
    changed_at INTEGER NOT NULL
);
CREATE INDEX variable_version_variable ON variable_version (variable_id);

CREATE TABLE project_location (
    project_id BLOB NOT NULL REFERENCES project (id) ON DELETE CASCADE,
    device_id BLOB NOT NULL,
    payload BLOB NOT NULL,
    last_seen INTEGER NOT NULL,
    PRIMARY KEY (project_id, device_id)
);

CREATE TABLE audit_event (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    payload BLOB NOT NULL
);

CREATE TABLE env_file_state (
    env_file_id BLOB NOT NULL REFERENCES env_file (id) ON DELETE CASCADE,
    device_id BLOB NOT NULL,
    payload BLOB NOT NULL,
    written_at INTEGER NOT NULL,
    PRIMARY KEY (env_file_id, device_id)
);

CREATE TABLE scan_root (
    id BLOB PRIMARY KEY,
    payload BLOB NOT NULL
);
