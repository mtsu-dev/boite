-- The names of what was sent or shown are searched like what was said, by `search.rs`: that of a file, or of a picture.
DROP TRIGGER parts_said;
DROP TRIGGER parts_said_anew;
DROP TRIGGER parts_unsaid;

-- What is searched of each part: its words, or the name after the last slash.
CREATE VIEW parts_words (part, text) AS
SELECT seq, CASE head ->> 'type' WHEN 'text' THEN name ELSE replace(name, rtrim(name, replace(name, '/', '')), '') END
FROM (
  SELECT seq, head, CASE head ->> 'type'
    WHEN 'text' THEN coalesce(head ->> 'displayText', head ->> 'text')
    WHEN 'image' THEN replace(head ->> 'alt', char(92), '/')
    ELSE replace(head ->> 'name', char(92), '/')
  END AS name
  FROM parts
  WHERE head LIKE '{"type":"text"%' OR head LIKE '{"type":"file"%' OR head LIKE '{"type":"artifact"%'
    OR head LIKE '{"type":"image"%'
);
CREATE TRIGGER parts_said AFTER INSERT ON parts BEGIN
  INSERT INTO words (rowid, text) SELECT part, text FROM parts_words WHERE part = new.seq;
END;
CREATE TRIGGER parts_said_anew AFTER UPDATE OF head ON parts BEGIN
  INSERT OR REPLACE INTO words (rowid, text) SELECT part, text FROM parts_words WHERE part = new.seq;
END;
CREATE TRIGGER parts_unsaid AFTER DELETE ON parts
WHEN old.head LIKE '{"type":"text"%' OR old.head LIKE '{"type":"file"%' OR old.head LIKE '{"type":"artifact"%'
  OR old.head LIKE '{"type":"image"%'
BEGIN
  DELETE FROM words WHERE rowid = old.seq;
END;
INSERT INTO words (rowid, text)
SELECT part, text FROM parts_words JOIN parts ON seq = part WHERE head NOT LIKE '{"type":"text"%' AND text IS NOT NULL;

-- Every word of the index, for what is looked for inside one.
CREATE VIRTUAL TABLE vocabulary USING fts5vocab (words, row);
