-- What `threads.stats` counts of a conversation without opening what was said in it: the messages a person asked with,
-- and the few that do not count as asked or that are compactions. Each question has one of these conditions, word for
-- word. The parts have one index for both, since a journal reads every one of them to make it, once.
CREATE INDEX messages_asked ON messages (thread, turn) WHERE data ->> 'role' = 'user';
CREATE INDEX parts_counted ON parts (message)
  WHERE head LIKE '{"type":"compaction"%' OR head ->> '$.activity.iteration' > 1;
CREATE INDEX turns_compact ON turns (thread, id) WHERE data ->> '$.execution.operation' = 'compact';
