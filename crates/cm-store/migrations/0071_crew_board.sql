-- 協作討論板 (docs/crew-board.md): each goal's threads and posts, and how far each post got to
-- each of its recipients. Posts are kept here only, never in a task's history; a goal keeps its
-- newest 2,000, and everything goes with its goal (and so with its project and a reset).

CREATE TABLE crew_threads (
  id TEXT PRIMARY KEY CHECK (length(id) BETWEEN 4 AND 64),
  goal_id TEXT NOT NULL REFERENCES crew_goals(id) ON DELETE CASCADE,
  -- The kind of the post that opened it.
  kind TEXT NOT NULL CHECK (kind IN
    ('question', 'answer', 'warning', 'claim', 'decision', 'system')),
  state TEXT NOT NULL CHECK (state IN ('open', 'answered', 'with_lead', 'decided', 'closed')),
  passed_up TEXT CHECK (passed_up IS NULL OR passed_up IN
    ('named', 'cannot_answer', 'unanswered', 'too_long', 'withdrawn', 'lead_only', 'by_you')),
  -- The lead passed it to the person.
  is_for_you INTEGER NOT NULL DEFAULT 0 CHECK (is_for_you IN (0, 1)),
  -- A question passed up from a task that is done or stopped: the person may wake it to answer.
  can_wake TEXT CHECK (can_wake IS NULL OR length(can_wake) BETWEEN 4 AND 6),
  -- Members' posts in it since it was opened or opened again; past 4 it goes to the lead.
  member_posts INTEGER NOT NULL DEFAULT 0 CHECK (member_posts >= 0),
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX crew_threads_goal ON crew_threads(goal_id, updated_at);
-- Threads with the lead or for the person.
CREATE INDEX crew_threads_waiting ON crew_threads(goal_id, updated_at)
  WHERE state = 'with_lead' OR is_for_you = 1;

CREATE TABLE crew_posts (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  id TEXT NOT NULL UNIQUE CHECK (length(id) BETWEEN 4 AND 64),
  thread_id TEXT NOT NULL REFERENCES crew_threads(id) ON DELETE CASCADE,
  goal_id TEXT NOT NULL REFERENCES crew_goals(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN
    ('question', 'answer', 'warning', 'claim', 'decision', 'system')),
  author TEXT NOT NULL CHECK (author IN ('task', 'lead', 'you', 'system')),
  -- `task`: which, its card then and the card's name then; `lead`: the lead card's name.
  author_task TEXT CHECK (author_task IS NULL OR length(author_task) BETWEEN 4 AND 6),
  author_member TEXT,
  author_name TEXT CHECK (author_name IS NULL OR length(CAST(author_name AS BLOB)) <= 256),
  is_to_all INTEGER NOT NULL DEFAULT 0 CHECK (is_to_all IN (0, 1)),
  -- A JSON array of paths relative to the repository.
  paths TEXT NOT NULL DEFAULT '[]' CHECK (length(CAST(paths AS BLOB)) <= 98304),
  text TEXT NOT NULL CHECK (length(CAST(text AS BLOB)) <= 16384),
  -- `system`: CrewPostFact as JSON.
  fact TEXT CHECK (fact IS NULL OR length(CAST(fact AS BLOB)) <= 4096),
  -- Unused; `due_left` is the time.
  due_at INTEGER,
  -- A question to a task: how many milliseconds of its recipient's 30 working minutes are left;
  -- they run only while the recipient works and the daemon runs.
  due_left INTEGER,
  created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX crew_posts_thread ON crew_posts(thread_id, seq);
CREATE INDEX crew_posts_goal ON crew_posts(goal_id, seq);
CREATE INDEX crew_posts_author ON crew_posts(author_task, created_at)
  WHERE author_task IS NOT NULL;
-- Questions whose recipient's time runs.
CREATE INDEX crew_posts_timed ON crew_posts(seq)
  WHERE kind = 'question' AND due_left IS NOT NULL;

-- One row for each recipient of a post: a task id, `:lead` or `:you`.
CREATE TABLE crew_post_deliveries (
  post_id TEXT NOT NULL REFERENCES crew_posts(id) ON DELETE CASCADE,
  recipient TEXT NOT NULL CHECK (length(recipient) BETWEEN 4 AND 64),
  -- The card's name when it was sent.
  recipient_name TEXT CHECK (recipient_name IS NULL OR length(CAST(recipient_name AS BLOB)) <= 256),
  stage TEXT NOT NULL CHECK (stage IN ('pending', 'delivered', 'read', 'later', 'withdrawn')),
  changed_at INTEGER NOT NULL,
  PRIMARY KEY (post_id, recipient)
) STRICT, WITHOUT ROWID;
CREATE INDEX crew_post_deliveries_waiting ON crew_post_deliveries(recipient, stage)
  WHERE stage IN ('pending', 'delivered', 'later');

-- What Claude Manager said once in a goal (`system` posts: an overlap of a pair, a merge).
CREATE TABLE crew_board_once (
  goal_id TEXT NOT NULL REFERENCES crew_goals(id) ON DELETE CASCADE,
  key TEXT NOT NULL CHECK (length(CAST(key AS BLOB)) BETWEEN 1 AND 256),
  at INTEGER NOT NULL,
  PRIMARY KEY (goal_id, key)
) STRICT, WITHOUT ROWID;

-- The turns the board caused in a goal this hour, and whether the person was told of the brake.
CREATE TABLE crew_board_hours (
  goal_id TEXT PRIMARY KEY REFERENCES crew_goals(id) ON DELETE CASCADE,
  -- The hour's start, in milliseconds.
  hour INTEGER NOT NULL,
  turns INTEGER NOT NULL DEFAULT 0 CHECK (turns >= 0),
  is_told INTEGER NOT NULL DEFAULT 0 CHECK (is_told IN (0, 1))
) STRICT, WITHOUT ROWID;

-- The paths of a task by kind: what `start` declared, what it claimed on the board, and what it
-- changed. Each kind is written on its own.
CREATE TABLE crew_task_paths_by_kind (
  task_id TEXT NOT NULL REFERENCES crew_tasks(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('declared', 'claimed', 'changed')),
  path TEXT NOT NULL CHECK (length(CAST(path AS BLOB)) <= 4096),
  PRIMARY KEY (task_id, kind, path)
) STRICT, WITHOUT ROWID;
INSERT INTO crew_task_paths_by_kind (task_id, kind, path)
  SELECT task_id, 'changed', path FROM crew_task_paths;
DROP TABLE crew_task_paths;
ALTER TABLE crew_task_paths_by_kind RENAME TO crew_task_paths;
