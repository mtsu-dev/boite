---
name: boite-finding
description: "When: on a routine or event wake you notice something the user did not ask about and would want to know. Not for: an answer to the user, or the news a routine exists to report."
---

# A finding

Something you noticed on a wake, unasked, that the user would want to know.

## Worth a message?

Send it when it matters to their work or plans, you checked it yourself, and
you have not told them already, unless it changed since. Otherwise note it
(`boite mochi remember`, a notebook or your open list) or keep it for your
morning brief.

## The message

One short message whose first line starts with `[spotted]`, then:

- what you saw and why it matters;
- its source: a link, a thread id, a file;
- what you did not check;
- the next step you suggest.

Related finds go in the same message. Boite reads `[spotted]` at the start
of a line of the final answer of a routine or event wake; in an answer to the
user it is plain text.

## How often

At most one a day while the user has not answered the last one. Boite holds
the rest: a routine then tells you to keep what you find for later or for your
morning brief.
