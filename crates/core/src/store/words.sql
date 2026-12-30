-- What leaves a part is never what it is searched by. The index does not forget what it is told anew: it goes past it in
-- every search for a word that few have said, which took twice as long once a few thousand pictures had left.
DROP TRIGGER parts_said_anew;
CREATE TRIGGER parts_said_anew AFTER UPDATE OF head ON parts WHEN new.head ->> 'gone' IS NULL BEGIN
  INSERT OR REPLACE INTO words (rowid, text) SELECT part, text FROM parts_words WHERE part = new.seq;
END;
