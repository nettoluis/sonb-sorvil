-- Refresh-token grace window: record why a token was revoked (revoked_at
-- already says when) and which token replaced it on rotation, so that a
-- client retrying a rotation whose response was lost can be told apart from
-- the reuse of a stolen token.

-- 'rotated'    exchanged for its successor (replaced_by)
-- 'superseded' an unused successor replaced by a retry within the grace window
-- 'reuse'      family revoked after a revoked token was presented
-- 'logout'     family revoked by logout
-- NULL         still valid, or revoked before this migration
ALTER TABLE refresh_tokens ADD COLUMN revoked_reason TEXT;

-- Id of the token issued when this one was rotated (latest one after retries).
ALTER TABLE refresh_tokens ADD COLUMN replaced_by TEXT;
