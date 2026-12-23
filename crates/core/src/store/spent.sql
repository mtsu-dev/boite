-- Whether the numbers of a turn were counted as they are read now. Those of an older Boite may be guesses.
ALTER TABLE turns ADD COLUMN sure INTEGER AS (data ->> '$.usage.buckets');
DROP INDEX turns_spent;
CREATE INDEX turns_spent ON turns
  (finished, thread, provider, model, input, output, cached, wrote, kept, cost, sure)
  WHERE finished IS NOT NULL;
