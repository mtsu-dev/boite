-- A letter that its reader can have is `received`, and `queued` only while it waits for another machine.
DROP INDEX letters_queued;
UPDATE letters SET data = json_set(data, '$.status', 'received') WHERE status = 'queued' AND data -> 'to' ->> 'coreId' = 'local';
CREATE INDEX letters_open ON letters (status) WHERE status IN ('queued', 'received', 'uncertain');
-- The message a letter was given in: how its turn ends says whether it was read.
ALTER TABLE letters ADD COLUMN message INTEGER;
CREATE INDEX letters_message ON letters (message) WHERE message IS NOT NULL;
