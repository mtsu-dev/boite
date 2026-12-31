-- The children that wait for what they left running, for `team/ends.rs`: a few of all the conversations, looked for at
-- each start.
CREATE INDEX threads_waiting ON threads (id) WHERE NOT archived AND data ->> '$.backgroundWait.state' = 'waiting';
