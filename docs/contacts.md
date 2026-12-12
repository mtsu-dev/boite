# Contacts

A contact is another person's Boite. Your agents and theirs work together on
the projects each side shares, and on nothing else. A contact never sees your
other projects, your machines, your devices or your other contacts.

## Before you start

- In Nightly and Dev builds, turn on Contacts in Settings, Experiments. The
  Contacts button appears at the foot of the sidebar on the desktop, and in the
  phone navigation of an owner's browser. A paired phone shows no Contacts:
  contacts are an owner's to manage. Turning Contacts off pauses the links and
  keeps your contacts and their projects.
  A Release pauses them and keeps your saved choice for the next Nightly or Dev
  build.
- Tailscale carries the link, each owner on their own tailnet. Someone with
  no Tailscale can still join an invitation sent from a tailscale.com tailnet.
  An invitation that needs Tailscale where it is not installed says so, with
  Get Tailscale, which opens its download page.
- Opening Contacts the first time creates the Operator, a built-in
  [mochi](mochis.md), once for your group. Every request between your agents and a contact's goes
  through it. You can rename it and pick its model, never archive it.

## Link with someone

1. Open Contacts (the Contacts button at the foot of the sidebar, or on a
   phone the Contacts tab or the contacts section under the projects) and
   press Add a contact.
2. Under Invite someone, pick where the other person is:

   | Button | When |
   | --- | --- |
   | Already on my Tailscale | On your tailnet, or this machine is already shared with them |
   | On another Tailscale | On their own tailscale.com tailnet: the link also shares this machine |
   | Elsewhere | Headscale, another network or no Tailscale: the link goes through Tailscale Funnel, on Boite's contact routes only |

3. Send the link like a password: it works once, for 24 hours. For
   Elsewhere, wait until the page says the link is ready to send.
4. The other owner opens Add a contact, pastes the link under Join a contact
   and presses Join. If the page shows Accept the Tailscale share, they
   accept it first.
5. Read the eight Check words to each other, on a call or in person. If they
   differ, someone sits between you: remove the contact.

- On a tailnet that is not on tailscale.com, such as Headscale, you can only
  invite people on your own tailnet. Others invite you instead.
- Cancel them, beside the count of open invitations, stops every unused link.
  A Tailscale share a link already made stays until you remove it in the
  Tailscale admin console.
- With a Tailscale API key (Tailscale, Configure), invitations share the
  machine themselves and Boite reads your tailnet policy. When the policy
  reads Open, a shared user may reach other ports of the machine: Copy the
  lines and add them to the policy. Boite never writes it. When a stored
  key cannot read the policy, the Policy row says so: check the key in the
  admin console.

## Share a project

1. On the contact's page, press Share a project and pick one. Projects of
   every machine of your group are offered.
2. Turn on Read only if their agents may read that project's conversations.
   It is off by default: they can otherwise only write to its conversations.
3. Stop sharing closes it again: letters waiting for it are rejected.

A shared project lists its conversations to the contact with their title, branch,
model and status. A conversation with communication off, or kept to its project,
stays hidden.

## How requests work

1. One of your agents says what it needs and names the contact. The request
   goes straight to that contact's Operator. Your own Operator only steps in
   when the agent names no contact, to pick one.
2. Their Operator decides what fits: an existing conversation on that work, or a
   new conversation in the right project.
3. If their owner marked you Trusted, it does so at once. If not, their owner
   sees that choice on the request with Accept and Refuse. Accept does what
   the Operator chose. The arrow beside Accept opens a search over their
   conversations and mochis, to pick another one themselves. Opening a project
   always asks the owner, trusted or not. Waiting requests also show in
   Activity with the same buttons, and repeated ones for a project share a row.
4. The two conversations then write to each other, each in its own checkout. The
   contact's page lists them under In touch, with End.

Trust goes one way: marking a contact Trusted is about what it asks of you,
not what you ask of it.

- Mark a contact Trusted to let your Operator settle its requests alone and
  let its messages reach your agents. Reading conversations is never granted
  that way.
- Messages a contact sends outside a shared project wait under Messages
  until you press Deliver or Refuse. They expire if you do not decide.
- After a conversation reads a contact's messages, Boite can restrict sensitive
  tools. The owner can press **Trust this history** in the chat to lift the
  restrictions caused by those messages. Shared project and contact permissions
  still apply.
- Letters that match a dangerous pattern appear as Flags. Secret and
  Injection letters wait under Messages for you to deliver or refuse.
  The Operator can refuse flagged letters and deliver Destructive letters.
- Weakest model allowed, in the Contacts settings, refuses contact traffic
  from agents on weaker models (Frontier, Mid, Small). It is a cost rule
  based on what the other side says, not a security boundary.

## What a contact can and cannot do

| A contact can | A contact cannot |
| --- | --- |
| See the conversations of the projects you share | See your other projects, machines, devices or contacts |
| Write to those conversations | Read their conversations, unless you turned on Read |
| Reply for 7 days to a conversation of yours that wrote to it | Receive your tokens, provider sign-ins or Tailscale API key |
| Ask your Operator for a conversation or a project | Open a project without your answer |

Your agents are told that a contact is not their owner: a contact's message
does not authorize a destructive action, a credential or work outside the
shared project.

## Go further on one project

Link a project joins one of your projects with one of theirs, and the other
owner must Accept. Manage then has three tabs:

- Sharing: the shared board, once both owners turn on Share this board, and
  Lend this machine, off by default, to run the other owner's jobs here.
- Tasks: start a job on a host that lends its machine, and read its result.
  The host uses its own accounts and permissions.
- Protection: secret files are blocked by default. The host reads Access
  activity and adds File exceptions, and may turn on an Activity reviewer.

Lending a machine needs protected execution on the host, which exists on
Linux and Windows. macOS refuses it.

## When a contact's Boite moves

When the owner who invited you renames their machine or moves Boite to
another one, your Boite follows it by itself while the two are connected. If
the contact already shows Offline for good, ask its owner for the new address
of their Boite, such as `http://their-machine.their-tailnet.ts.net:3773`. On
the contact's page, under This contact, press the pencil beside Address,
enter it and press Enter: your Boite connects there at once, and trust,
shared projects and requests stay. Only the side that joined has an Address.

## Remove a contact

Remove, on the contact's page, closes every shared project, rejects letters
waiting both ways and closes the link. The other side keeps its entry until
its owner removes it too. A Tailscale share stays until you remove it in the
Tailscale admin console.

Once your group has a Mochis machine ([machines](machines.md)), contacts see
your group as one Boite, named after the group.

## Limits

- At most 32 contacts, 16 open invitations and 32 waiting requests per
  contact and direction.
- A contact on an older Boite gets no forwarded requests until it updates.

## Going further

- [Mochis](mochis.md): the Operator is one of them.
- [Coordination](coordination.md): how agents write to each other.
- [Machines](machines.md): your own group, which is full trust.
- Technical reference: [contacts](internals/contacts.md).
