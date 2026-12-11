-- 協作討論板 phase 2 (docs/crew-board.md 〈驗證員〉, 〈協定、資料與相容〉).
--
-- A post a member without MCP wrote as a `CM-POST` line in its last message, which Claude
-- Manager read out of the text: the app says so.
ALTER TABLE crew_posts ADD COLUMN from_text INTEGER NOT NULL DEFAULT 0 CHECK (from_text IN (0, 1));

-- Who verifies a task once it reports done, and how far that got: JSON the daemon writes
-- (the verifier card, how it was chosen, the review task, the round, the state). Tasks made
-- before have none and are not verified.
ALTER TABLE crew_tasks ADD COLUMN verification TEXT
  CHECK (verification IS NULL OR length(CAST(verification AS BLOB)) <= 4096);
