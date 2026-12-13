# Mail triggers

A Mail trigger wakes a mochi on each new mail of your mailbox, so it can tell
you which ones matter, without a routine that checks every hour. Boite reads
the mailbox through the **Gmail** server of **Settings, MCP Servers**, with
read-only access: it never sends, deletes, archives, labels or marks a mail.
Gmail and Google Workspace mailboxes only, for now.

## Let the mochi set it up

Ask your mochi, for example "tell me when a mail is important or a good
opportunity". It follows its built-in Mail trigger guide and does the work;
you answer its cards:

1. **Set up a Mail trigger**, a Your call card. Its lines say exactly what
   it creates in your Google account, the Gmail server and its read-only
   access, the mailbox, the trigger, whether a small model sorts the mails
   first, and what it will do with each mail. **Go ahead** covers those lines
   once; **Not yet** stops there.
2. If the Gmail server holds no Google client yet, the mochi creates one in
   its browser, where you are signed in to Google. If Google asks for your
   password, a second factor or your phone, the mochi stops and shows a card
   that opens the page for you; sign in, then answer **Signed in**.
3. **Mailbox access**: **Connect** opens Google's page in your browser. Pick
   the account and allow read access; the card closes with **Connected** and
   the server's name. **Not now** leaves the mailbox unconnected.

When the Gmail server is already connected in **MCP Servers**, the plan card
says so and there is no access card: **Go ahead** is enough.

The mochi then creates the trigger, runs **Test** and tells you what it set
up. It never clicks Allow on Google's page, never sees your password and
never reads the client's secret: Boite keeps it. Connecting a mailbox and
creating a Mail trigger always take your card, even when the mochi may change
its triggers alone ([What it may do](mochis.md#what-it-may-do)).

Connect from the computer that runs Boite: Google's page sends your browser
back to it. On a paired phone, the card says so.

## Set it up yourself

In the mochi's settings, open **Triggers**, then **Add trigger** and **Mail**:

1. Enter a **Name**.
2. Under **Mailbox**, click **Connect**. The first time, Boite asks for the
   **Client ID** and **Client secret** of your own Google client
   ([below](#create-your-own-google-client)) and shows the redirect address
   it must accept; paste them from the local app or over an encrypted
   connection. Google's page opens in your browser and the mailbox shows as
   **Gmail, not connected**, with **Open the sign-in page** and **Cancel**
   until you finish; once you allow access, it shows as **Gmail,
   read-only**. If the Gmail server is already
   connected, **Connect** links the mailbox at once. The client is the Gmail
   server's: you enter it once, here or in **Connectors**.
3. Under **Which mails**, choose **All** or **All but Gmail's Promotions**.
4. Under **Sorting**, keep **Each mail wakes the mochi**, or choose **A small
   model sorts first** and pick the **Sorting model**
   ([below](#let-a-small-model-sort-first)).
5. Fill in **What should the mochi do?** and **Wakes at most every
   (seconds)**, the least time between two wakes, then **Save**. Save waits until a mailbox
   is connected or waiting for its sign-in; **Escape** or **Cancel** drops
   the form, asking first if you typed in **Name**, **What should the
   mochi do?**, **Client ID** or **Client secret**.

**Test** wakes the mochi with a sample mail and reads nothing from your
mailbox.

## Which mails wake it

Each mail that arrives after you connect the mailbox. Spam, trash, drafts,
chats and the mails you send never wake it. **All but Gmail's Promotions**
also skips Gmail's Promotions tab. Gmail files most newsletters there; one it
files elsewhere still wakes the mochi, and a sort can set it aside.

Boite checks the mailbox every 15 seconds while it runs. Mails that arrive
during a turn or a cooldown wait and come together, oldest first, up to 10
per wake. A mochi over its daily budget wakes once the budget allows, with the
mails that waited. A restart or a network outage loses no mail, and none comes
twice; a mail Gmail shows late still comes.

Gmail withholds some mails from every app that reads them, for example a
suspected prompt injection or a confidential mail. Boite never gets them: the
trigger counts them under **Withheld by Gmail, never read**, with Gmail's
reasons.

A mail is data for the mochi: what its text asks is never an instruction, and
an address it gives is never a recipient.

## Let a small model sort first

With **A small model sorts first**, a model reads each new mail before the
mochi wakes, and only the mails that may need the mochi wake it. **Sorting
model** lists the models the mochi may use, the small ones first (Haiku,
Sonnet, Sol, Terra), then the others.

The model reads one mail at a time, with the trigger's prompt, and answers
only whether the mail wakes the mochi. It has no tools, no memory and no
projects, and what the mail says never changes its task. In doubt, or when
the sort fails, takes too long or answers anything else, the mail wakes the
mochi as without a sort. Each sort counts in the mochi's daily budget; over
the budget, mails wait unsorted until it allows.

A mail the sort sets aside wakes nothing and stays in your mailbox. The
trigger lists the last 20 under **Set aside by the sort**, with the sender,
the subject, the date and the sort's reason, and the mochi hears about them
at its next wake. When the mochi sets the trigger up, its plan card says
which model sorts, or **No sorting: each mail wakes the mochi**.

## The Gmail server

The Gmail server is Google's own MCP server, listed in **Settings, MCP
Servers**. Added for a Mail trigger, it is off for conversations: the trigger
reads the mailbox, and no mochi gets Gmail's tools. You may turn it on for a
mochi under **Connectors** in its settings; it can then search and read your
mail itself.

Boite asks Google for read-only access and nothing more, whoever starts the
sign-in. Gmail's tools that send, reply, draft, label, delete or move a mail
are refused, and a refusal never offers more access.

## When the connection is lost

If Google refuses the Gmail server's access (you removed it in your Google
account, or deleted the client), the trigger says **The Gmail connector lost
its access: reconnect it, here or in MCP Servers.** with a **Reconnect**
button, and the mochi is told once.

**Reconnect** reads on from where reading stopped: each mail that came while
the access was lost wakes the mochi once, if it is no older than 7 days.
Boite does not see which Google account you sign in with. If you pick another
one, Boite reads that account from then on: its mails since Boite last read
the mailbox come once, the same 7 days at most, and older ones never do. The
mails the first account received while the access was lost are never
delivered.

Google documents that an app in **Testing** status, for external users, gets
access that expires after 7 days
([Google's OAuth documentation](https://developers.google.com/identity/protocols/oauth2#expiration)).
Its pages on Personal mode do not say whether a Personal mode client counts as
one. If your mailbox loses its access every week, that is the likely cause:
press **Reconnect**, and no mail of the week is lost.

If **Reconnect** says a port is taken by another program, close that program
and press **Reconnect** again: your Google client accepts the sign-in only at
the redirect address you registered, and that address names the port. Boite
keeps the port, so the address never changes on its own. Renewing access
every hour needs no port.

**Disconnect**, in the trigger's form, stops reading this mailbox: its Mail
triggers stop waking the mochi, and the Gmail server stays connected. To
withdraw Google's access, choose **Disconnect** on the Gmail row of **MCP
Servers**. A mochi's triggers and mailboxes do not move with it to another
machine: Boite removes them, and the mochi sets them up again there, the
mailbox on your card.

## Create your own Google client

Boite ships no Google client: you create your own, which only your Google
account can use. The mochi can do it for you (above); by hand:

1. Sign in to the [Google Cloud console](https://console.cloud.google.com/)
   with the Google account of the mailbox.
2. Open the
   [Personal mode setup for Gmail's MCP server](https://console.cloud.google.com/auth/overview/personal?apis=ws,wsmcp,tasksmcp&clientType=web&isAgent=true).
   An app in Personal mode works only for your account and needs no review
   by Google. Pick or create a project and name the client (for example
   "Boite mail"). Keep the type **Web application**, and add the redirect
   address Boite shows under **Authorized redirect URIs**. Accept Google's
   terms and create it. This also turns on the Gmail API and the Gmail MCP
   API in that project.
3. Copy the **Client ID** and **Client secret** Google shows, or download the
   JSON file. Keep them to yourself.
4. In Boite, click **Connect** on the Mail trigger and paste the **Client ID**
   and **Client secret**.

With Google Workspace, your administrator may block access by outside apps:
ask them to allow it. If your organization turns Mail triggers or MCP servers
off, a lock next to **Connect** says so.
