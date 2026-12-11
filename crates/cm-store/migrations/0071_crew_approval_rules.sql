-- Fewer approvals (docs/crew.md〈指令核准〉): what was approved for the rest of a task or, for a
-- script that stays the same, for its goal; the scripts members asked to run, as they read then;
-- and rules 駕駛員 proposes for its goal, which only the person makes active.

-- Commands approved for the rest of their task (`always`), which a restart keeps.
CREATE TABLE crew_task_allowed (
  task_id TEXT NOT NULL REFERENCES crew_tasks(id) ON DELETE CASCADE,
  command TEXT NOT NULL CHECK (length(CAST(command AS BLOB)) <= 16384),
  approved_by TEXT NOT NULL CHECK (approved_by IN ('user', 'lead')),
  at INTEGER NOT NULL,
  PRIMARY KEY (task_id, command)
) STRICT, WITHOUT ROWID;

-- Commands that run a script, approved for every task of their goal while the script's content,
-- by its SHA-256 in hex, stays the same (`always`).
CREATE TABLE crew_goal_allowed (
  goal_id TEXT NOT NULL REFERENCES crew_goals(id) ON DELETE CASCADE,
  command TEXT NOT NULL CHECK (length(CAST(command AS BLOB)) <= 16384),
  sha256 TEXT NOT NULL CHECK (length(sha256) = 64),
  approved_by TEXT NOT NULL CHECK (approved_by IN ('user', 'lead')),
  at INTEGER NOT NULL,
  PRIMARY KEY (goal_id, command, sha256)
) STRICT, WITHOUT ROWID;

-- The scripts members of a goal asked to run, as they read when asked: what the approval card
-- shows, and the version approved last that a changed one is compared with. `path` is as the
-- command names it, from the task's folder; `text` is NULL for one that is not text or is longer
-- than the card shows.
CREATE TABLE crew_scripts (
  id INTEGER PRIMARY KEY,
  goal_id TEXT NOT NULL REFERENCES crew_goals(id) ON DELETE CASCADE,
  path TEXT NOT NULL CHECK (length(CAST(path AS BLOB)) <= 4096),
  sha256 TEXT NOT NULL CHECK (length(sha256) = 64),
  bytes INTEGER NOT NULL CHECK (bytes >= 0),
  text TEXT CHECK (text IS NULL OR length(CAST(text AS BLOB)) <= 65536),
  asked_at INTEGER NOT NULL,
  approved_at INTEGER,
  UNIQUE (goal_id, path, sha256)
) STRICT;

-- A goal's rules: a command (`exact`), a command's start (`prefix`), a folder members may read
-- (`read`) or a program they may run (`tool`). 駕駛員 proposes one; only the person makes it
-- active, and may revoke it. `hits` counts the commands it approved without asking.
CREATE TABLE crew_rules (
  id TEXT PRIMARY KEY CHECK (length(id) BETWEEN 4 AND 64),
  goal_id TEXT NOT NULL REFERENCES crew_goals(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('exact', 'prefix', 'read', 'tool')),
  value TEXT NOT NULL CHECK (length(CAST(value AS BLOB)) <= 16384),
  reason TEXT CHECK (reason IS NULL OR length(CAST(reason AS BLOB)) <= 4096),
  state TEXT NOT NULL CHECK (state IN ('proposed', 'active', 'declined', 'revoked')),
  proposed_at INTEGER NOT NULL,
  decided_at INTEGER,
  hits INTEGER NOT NULL DEFAULT 0 CHECK (hits >= 0),
  hit_at INTEGER
) STRICT;
CREATE INDEX crew_rules_goal ON crew_rules(goal_id, proposed_at);
