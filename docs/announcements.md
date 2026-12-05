# News from Boite

The Boite team sometimes has something to tell everyone who uses the app: a
new release, a known problem, a change worth knowing about. These messages
show up behind one button, so nothing interrupts your work.

## Reading the messages

The megaphone button sits at the foot of the sidebar, right after the update
button. On a phone it is at the top of the Activity, Contacts and Mochis
screens, beside the settings gear: the conversation list's top row has no room
left. In a narrow desktop window it is at the foot of the side panel, next to
the update button.

- A dot on the button means a message you have not read yet.
- Press the button to open the list, newest first. Each message shows its
  title, its date and its text, and a Read more link when it has one. The
  link opens in your browser.
- Opening the list marks what it shows as read, on every device paired with
  the same Boite: the dot goes away on your phone too. Messages that were new
  keep a New mark until you close the list.
- With no message yet, the list says so.

If Boite could not check for new messages (no network, for example), the list
keeps the last messages it received and says it could not check.

When the app moved you from Nightly to Release by itself
([Moved to Release automatically](updates.md#moved-to-release-automatically)),
the first message in the list says so. Reading it there counts as Got it.

## Which messages you see

A message can be meant for one channel (Release or Nightly), for some versions
of Boite only, or until a date. You only see the ones that apply to the app
you run. Messages are written in English, and in French when the team wrote a
French version; the app shows the one in its language.

## Privacy

Boite fetches the list from GitHub the first time the app asks for it, then at
most every six hours while the app is open. The request carries nothing about
you or your work. The list and what you have read stay on the machine that
runs Boite.

An organization that turns off update checks with its
[policy file](privacy.md#the-admin-policy-file-for-organizations) turns this fetch off too: the
list then says the organization turned it off.
