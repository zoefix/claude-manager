-- Claude and Codex side by side: which of the two an account has (docs/data-model.md). Every
-- account from before has Claude alone.
ALTER TABLE instances ADD COLUMN has_claude INTEGER NOT NULL DEFAULT 1 CHECK (has_claude IN (0, 1));
ALTER TABLE instances ADD COLUMN has_codex INTEGER NOT NULL DEFAULT 0
  CHECK (has_codex IN (0, 1) AND has_claude + has_codex > 0);

-- An account's Codex as last seen, for when its Linux is off. Never a token.
CREATE TABLE codex_accounts (
  instance_id TEXT PRIMARY KEY REFERENCES instances(id) ON DELETE CASCADE,
  version TEXT,
  sign_in TEXT CHECK (length(CAST(sign_in AS BLOB)) <= 4096),
  models TEXT CHECK (length(CAST(models AS BLOB)) <= 262144),
  quota TEXT CHECK (length(CAST(quota AS BLOB)) <= 16384)
) STRICT;

-- Its conversations with Codex as Codex last listed them, which the lists are made from. An empty
-- preview: it began with nothing but a paste. A headless one ran as `codex exec` runs it, and nobody
-- took it up here; an archived one is in no list. `wants_delete`: the person deleted it here, and
-- Codex keeps it for those forked from it: archived until they are gone, deleted then.
CREATE TABLE codex_threads (
  instance_id TEXT NOT NULL REFERENCES instances(id) ON DELETE CASCADE,
  thread_id TEXT NOT NULL CHECK (length(thread_id) = 36),
  cwd TEXT NOT NULL,
  title TEXT,
  preview TEXT,
  is_headless INTEGER NOT NULL DEFAULT 0 CHECK (is_headless IN (0, 1)),
  is_archived INTEGER NOT NULL DEFAULT 0 CHECK (is_archived IN (0, 1)),
  wants_delete INTEGER NOT NULL DEFAULT 0
    CHECK (wants_delete IN (0, 1) AND wants_delete <= is_archived),
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (instance_id, thread_id)
) STRICT;
CREATE INDEX codex_threads_newest ON codex_threads(instance_id, updated_at);

ALTER TABLE crew_members ADD COLUMN provider TEXT NOT NULL DEFAULT 'claude' CHECK (provider IN ('claude', 'codex'));
ALTER TABLE crew_goals ADD COLUMN lead_provider TEXT NOT NULL DEFAULT 'claude' CHECK (lead_provider IN ('claude', 'codex'));
