# News from Boite

The Boite team sometimes has something to tell everyone who uses the app: a
new release, a known problem, a change worth knowing about. These messages
show up at the bottom of Activity, so nothing interrupts your work.

## Reading the messages

Open Activity: the sidebar's Activity button on the desktop, the inbox button
beside the gear at the top of a phone's lists. News from Boite is its last section, under what
needs you and the updates. Before your first project and mochi, with the sidebar folded, or
in a desktop window narrower than a phone, the Activity button sits in the
title bar, beside Settings.

- A dot on the Activity button or tab means a message you have not read yet.
  It is a dot, never a number: news does not add to the count of what waits
  on you, and while that count shows, the dot keeps out of its way.
- Each message is a card with its date, its title and the first line of its
  text.
- Press a card to read the whole message, and Read more when it has a link.
  The link opens in your browser. Press it again to fold it.
- A message stays until you dismiss it, as an update stays until you read it:
  the cross at the end of its first line (it shows when you point at the card,
  always on a phone), or Mark news as read for all the news at once.
  A dismissed message leaves Activity on every device paired with the
  same Boite, and the dot goes away once none is left.
- With no messages or version history left, the section disappears.

### Version notes

When a build includes notes, up to two changes appear under its Nightly
date or Release number. Expand the list to see the rest by topic. The cross
hides the note immediately. For a few seconds, press Undo to bring it back.
Mark news as read also clears the note.

Notes open in English. In the French interface, press Traduire on the
note to read it in French. Original switches back. This works in History
too. The first translation uses the title model on the connected machine and
counts against that account's usage. Boite saves the translation there for
later. If the model is unavailable, you can still read the English note.

History keeps the last 12 versions with notes opened on this machine,
including the current one. Reading a past note leaves it hidden in Activity.
The notes travel with Boite and work offline. A phone sees the history of the
machine it connects to.

If Boite could not check for new messages (no network, for example), the
section keeps the last messages it received and says it could not check.

When the app moved you from Nightly to Release by itself
([Moved to Release automatically](updates.md#moved-to-release-automatically)),
the first message says so. Dismissing it there counts as Got it.

## Which messages you see

A message can be meant for one channel (Release or Nightly), for some versions
of Boite only, or until a date. You only see the ones that apply to the app
you run. Team messages are written in English, and in French when the team wrote a
French version; the app shows the one in its language.

## Privacy

Boite fetches the list from GitHub the first time the app shows the Activity
button, then at most every six hours while the app is open. The request carries nothing about
you or your work. The list and what you have read stay on the machine that
runs Boite.

An organization that turns off update checks with its
[policy file](privacy.md#the-admin-policy-file-for-organizations) turns this fetch off too. Messages received before stay, and the section says
the organization turned the fetch off, even when no message was ever received.
