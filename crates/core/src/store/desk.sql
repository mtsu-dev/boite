-- Why a mochi had a conversation on its desk before a person gave it to it. Nothing where that alone put it there.
ALTER TABLE desk ADD COLUMN before TEXT;
-- A person put it there, so that it stays when the mochi works in its project no more.
ALTER TABLE desk ADD COLUMN lasting INTEGER NOT NULL DEFAULT 0;
