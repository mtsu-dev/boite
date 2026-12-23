-- The calls that started agents, few among a great many, for `team/natives.rs`: what it asks has to say this word for
-- word.
CREATE INDEX parts_natives ON parts (message, idx) WHERE substr(head, 1, 14) = '{"type":"tool"'
  AND (head -> 'nativeAgents' IS NOT NULL OR lower(head ->> 'name') IN ('agent', 'task', 'subagent'));
