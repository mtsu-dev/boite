-- What contacts wrote to conversations of other machines of the group: `contacts/mailboxes.rs`. It is `queued` until
-- that machine has it.
CREATE TABLE mailbox_letters (
  mailbox TEXT NOT NULL,
  id      TEXT NOT NULL,
  data    TEXT NOT NULL,
  PRIMARY KEY (mailbox, id)
) WITHOUT ROWID;
