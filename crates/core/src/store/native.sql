-- The calls that gave work to an agent inside the agent, for `team/native.rs`: a few of all the parts there are.
CREATE INDEX parts_native ON parts (message)
  WHERE head ->> 'type' = 'tool'
    AND (lower(head ->> 'name') IN ('agent', 'task', 'subagent') OR head ->> 'nativeAgents' IS NOT NULL);
