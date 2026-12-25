-- Counts the vault keys that this vault has had. A program that opened the vault with the previous one must
-- not write with it.
ALTER TABLE vault_header ADD COLUMN key_generation INTEGER NOT NULL DEFAULT 1;

-- A change of the vault key that has not ended, with the new one. It belongs to one device, so backups leave
-- it out.
CREATE TABLE sync_rotation (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    payload BLOB NOT NULL
);
