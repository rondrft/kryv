-- Everything here belongs to one device, so backups leave it out.

-- The account, its session and the last link of the chain of changes.
CREATE TABLE sync_account (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    payload BLOB NOT NULL
);

-- What the server has of each record. There is no reference to it, because its table depends on the
-- kind, and because the server can have records of a project that is not kept here.
CREATE TABLE sync_state (
    kind INTEGER NOT NULL,
    id BLOB NOT NULL,
    payload BLOB NOT NULL,
    PRIMARY KEY (kind, id)
);

-- The value of this device for a variable that another one changed too, until the user chooses.
CREATE TABLE sync_conflict (
    variable_id BLOB PRIMARY KEY REFERENCES variable (id) ON DELETE CASCADE,
    payload BLOB NOT NULL,
    found_at INTEGER NOT NULL
);

-- The group that was being sent, in case the answer does not arrive. Otherwise it would come back
-- later as if another device had made those changes.
CREATE TABLE sync_sending (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    payload BLOB NOT NULL
);
