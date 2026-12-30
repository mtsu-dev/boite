-- The conversations that a person has yet to look at, which each notification counts.
CREATE INDEX threads_calling ON threads (id)
  WHERE NOT archived AND (data ->> 'unread' OR data ->> 'status' = 'waiting');
