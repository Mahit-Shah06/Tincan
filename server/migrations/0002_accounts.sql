DROP TABLE users;

CREATE TABLE accounts (
  name TEXT PRIMARY KEY,
  salt TEXT NOT NULL,
  lock TEXT NOT NULL,
  created INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE devices (
  key TEXT PRIMARY KEY,
  name TEXT NOT NULL REFERENCES accounts (name),
  added INTEGER NOT NULL
) WITHOUT ROWID;

CREATE INDEX devices_by_name ON devices (name, added);
