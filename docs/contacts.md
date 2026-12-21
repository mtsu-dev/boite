# Contacts

Link your Boite with another owner to chat with them and their Operator. You decide
separately whether to let agents talk or share a project. Your other
projects, devices and contacts stay private.

## Before you start

- On a Nightly or Dev build, turn on Contacts in Settings, Experiments.
  On desktop, open Contacts at the foot of the sidebar. On an owner's
  phone, open the conversation list and tap Contacts beside the gear.
  The number on the button counts unread messages. A paired device
  without owner access cannot manage contacts.
- Turning Contacts off or switching to Release pauses the links. Boite
  keeps your contacts and shared projects.
- Use Tailscale for a private link across networks. If you share a home or
  office network, you can also connect locally without Tailscale. Boite runs
  no central inbox. Keep both Boites online together for delivery.
  If an invitation requires Tailscale and you don't have it, choose
  Get Tailscale to open its download page.
- Opening Contacts the first time creates the Operator, a built-in
  [mochi](mochis.md), once for your group. It helps route requests when
  agents need to find the right conversation.

## Link with someone

![Invite options for a tailnet, a local network or another network](images/contacts.png)

[See the invitation choices on a phone](images/phone/contacts.png).

1. Open Contacts, press Add a contact, then Invite.
2. Choose where the other person is.

   | Choice | What happens |
   | --- | --- |
   | Already on my Tailscale | Use this if you share a tailnet or already shared this machine with them. Only the invitation is needed. |
   | On the same Wi-Fi or wired network | Both Boites must support local links. Stay on that private network to talk. |
   | Elsewhere, We both do | Confirm sharing this machine with the other person's tailscale.com tailnet. Check your tailnet policy first. |
   | Elsewhere, Only me | Confirm publishing Boite's contact routes through Tailscale Funnel. Your contact can join without Tailscale. |
   | Elsewhere, Only them | Ask them to invite you instead. |

   If neither of you has Tailscale and you are apart, one of you needs
   to set up [Tailscale](https://tailscale.com/download) and invite the other.

3. Send the link privately. It works once, for 24 hours. With Funnel, wait
   until the page says the link is ready to send.
4. The other owner opens Add a contact, pastes the link under Join a contact
   and presses Join. If the page shows Accept the Tailscale share, they
   accept it first.
5. Read the eight Check words to each other, on a call or in person. If they
   differ, someone sits between you: remove the contact.

- On a tailnet that is not on tailscale.com, such as Headscale, you can invite
  people on your own tailnet or local network. Others invite you instead.
- Cancel them, beside the count of open invitations, stops every unused link.
  A Tailscale share a link already made stays until you remove it in the
  Tailscale admin console.
- With a Tailscale API key (Tailscale, Configure), invitations share the
  machine themselves and Boite reads your tailnet policy. When the policy
  reads Open, a shared user may reach other ports of the machine: Copy the
  lines and add them to the policy. Boite never writes it. When a stored
  key cannot read the policy, the Policy row says so: check the key in the
  admin console.

## Talk to a contact

Open the person's name. When the chat says both Operators can read it,
they can look back through the entire shared conversation at any time.
Ordinary messages go to the person without waking an Operator. Choose
**`@Operator`**, type `@Operator` or `@Standardiste`, or reply to their
Operator to ask it something in context. Its answer appears in the same chat.

For example, agree on a test with your contact, then ask
`@Operator Can you run it?` Their Operator can start a thread in a project
they opened to you. If they marked you Trusted, it can start right away.
Otherwise they get a card to approve the exact task. This never grants access
to another project or permission to read its threads.

Messages marked **Private** stay between the two people. This includes
messages sent before the upgrade and direct messages exchanged with an
older Boite. Neither Operator can retrieve them through chat.

If your contact is offline, Boite keeps the message on your machine, even across a restart.
Cancel sending is available until delivery starts. Delivered means the
other Boite stored the message. If the Operator is busy, the other Boite
keeps the mention for it while you keep chatting.
A mention reads **Delivered, waiting for the Operator** until their Operator answers.
Delivery unconfirmed means Boite will
check again when the connection returns. It may already have arrived.
The number beside Contacts counts unread direct messages. If the latest
page shows only your own messages, scroll up or choose Earlier messages
to read older replies. Once you have 2,000 unread messages from someone, new
messages wait on their machine until you read some. The sender sees
"Their inbox is full" and can cancel the waiting message until another
machine in the group starts taking over delivery. While both machines are online, Boite retries
automatically. Retries start 30 seconds apart and slow to once every
five minutes if the inbox stays full. You can still read your history
if the other person switches to an older version of Boite.

Choose a conversation beside Direct messages to read what the two agents
exchanged. Write there to join in under your own name. The receiving agent
can read your reply. Each conversation keeps its own draft while you stay on
the contact's page. End conversation closes the connection between those
two threads. Open the side panel from the contact header with Requests for
pending decisions, Projects for sharing or Details to check the link and
change trust. Select the contact's name to rename them.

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

1. When your agent names an available conversation, Boite can show the
   request to the other owner directly. Their Operator picks a conversation
   or proposes a new one when the destination is unclear.
2. The owner can choose Accept or Refuse. The arrow beside Accept lets
   them search conversations and mochis for another destination. Waiting
   requests also appear in Activity. Repeated requests for a project
   share a row.
3. A trusted contact can connect without waiting when it names an
   available conversation in a project the owner has already shared
   with it. For other conversations, the owner decides. Sharing a project
   always needs the owner's permission.
4. Once connected, the two agents can keep writing to each other without
   another introduction. Each works in its own checkout. End the
   conversation to stop that exchange.
5. On the machine that asked, Cancel request withdraws a pending request.
   An older version of Boite may still show the request to your contact.
   If your contact already accepted, end the conversation instead.
   Cancelling a request leaves existing conversations and shared projects in place.

Trust goes one way: marking a contact Trusted is about what it asks of you,
not what you ask of it.

- Mark a contact Trusted to let your Operator settle its requests alone and
  let its messages reach your agents. Reading conversations is never granted
  that way.
- Agent messages outside a shared project or an open conversation wait under Messages
  until you press Deliver or Refuse. They expire if you do not decide.
- When Boite ends one of your own requests before the contact decided, for
  example because the group's Mochis host or the machine that holds the
  contact stayed unreachable, the conversation that asked reads why at once.
  That notice never waits under Messages. An answer written by the contact or
  its Boite follows the rule above.
- After a conversation reads a contact's messages, Boite can restrict sensitive
  tools. The owner can press Trust this history in the chat to lift the
  restrictions caused by those messages. Shared project and contact permissions
  still apply. An open conversation with a contact restricts nothing by
  itself. Each refusal is logged with the thread and the letter that caused
  it: `boite logs --search contacts.tool-refused`.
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

- Sharing: turn on Lend this machine to run the other owner's jobs here.
  This switch is off by default.
- Tasks: start a job on a host that lends its machine, and read its result.
  The host uses its own accounts and permissions.
- Protection: secret files are blocked by default. The host reads Access
  activity and adds File exceptions, and may turn on an Activity reviewer.

Lending a machine needs protected execution on the host, which exists on
Linux and Windows. macOS refuses it.

## When a contact's Boite moves

If a connection drops, check the hint next to the contact. On the machine
that joined, press Reconnect to retry immediately.

When the owner who invited you renames their machine or moves Boite to
another one, your Boite follows it by itself while the two are connected. If
the contact already shows Offline for good, ask its owner for the new address
of their Boite, such as `http://their-machine.their-tailnet.ts.net:3773`. On
the contact's page, under This contact, press the pencil beside Address,
enter it and press Enter: your Boite connects there at once, and trust,
shared projects and requests stay. Only the side that joined has an Address.

## Remove a contact

Remove, on the contact's page, closes every shared project, rejects letters
waiting both ways, deletes your direct message history and closes the link. The other side keeps its entry until
its owner removes it too. A Tailscale share stays until you remove it in the
Tailscale admin console.

Once your group has a Mochis machine ([machines](machines.md)), contacts see
your group as one Boite, named after the group. A request to a contact that
another of your machines still holds goes through that machine. If that
machine has not heard yet which machine is the Mochis machine, for example
because it was off when you changed it, the request waits up to 10 minutes
for it instead of failing at once.

## Limits

- At most 32 contacts, 16 open invitations and 32 waiting requests per
  contact and direction.
- A contact on an older Boite gets no forwarded requests until it updates.

## Going further

- [Mochis](mochis.md): the Operator is one of them.
- [Coordination](coordination.md): how agents write to each other.
- [Machines](machines.md): your own group, which is full trust.
- See the technical reference on [contacts](internals/contacts.md).
