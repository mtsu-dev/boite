# Mail triggers

A Mail trigger wakes a mochi on each new mail of your mailbox, so it can tell
you which ones matter, without a routine that checks every hour. Boite reads
the mailbox read-only: it never sends, deletes, archives or marks a mail.
Gmail and Google Workspace mailboxes only, for now.

## Let the mochi set it up

Ask your mochi, for example "tell me when a mail is important or a good
opportunity". It follows its built-in Mail trigger guide and does the work;
you answer its cards:

1. **Set up a Mail trigger**, a Your call card. Its lines say exactly what
   it creates in your Google account, the read-only access, the mailbox, the
   trigger, whether a small model sorts the mails first, and what it will do
   with each mail. **Go ahead** covers those lines
   once; **Not yet** stops there.
2. If Boite holds no Google client for you yet, the mochi creates one in its
   browser, where you are signed in to Google. If Google asks for your
   password, a second factor or your phone, the mochi stops and shows a card
   that opens the page for you; sign in, then answer **Signed in**.
3. **Mailbox access**: **Connect** opens Google's page in your browser. Pick
   the account and allow read access; the card closes with **Connected** and
   the address. **Not now** leaves the mailbox unconnected.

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
   ([below](#create-your-own-google-client)); paste them from the local app
   or over an encrypted connection. Google's page opens in your browser; once
   you allow access, the mailbox shows as `you@example.com (Google)`.
3. Under **Which mails**, choose **All** or **All but promotions and
   newsletters**.
4. Under **Sorting**, keep **Each mail wakes the mochi**, or choose **A small
   model sorts first** and pick the **Sorting model**
   ([below](#let-a-small-model-sort-first)).
5. Fill in **What should the mochi do?** and the **Cooldown (seconds)**, then
   **Save**.

**Test** wakes the mochi with a sample mail and reads nothing from your
mailbox.

## Which mails wake it

Each mail that arrives after you connect the mailbox. Spam, trash, drafts and
the mails you send never wake it. **All but promotions and newsletters** also
skips Gmail's Promotions tab and mailing lists.

Boite checks the mailbox every 15 seconds while it runs. Mails that arrive
during a turn or a cooldown wait and come together, up to 10 per wake. A
mochi over its daily budget wakes once the budget allows, with the mails that
waited. A restart or a network outage loses no mail, and none comes twice.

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

## When the connection is lost

If Google refuses Boite's access (you removed it in your Google account, or
deleted the client), the trigger says **The mailbox lost its connection:
connect it again.** with a **Reconnect** button, and the mochi is told once.

**Disconnect**, in the trigger's form, gives up Boite's access to the mailbox
and keeps the client for the next **Connect**. A mochi's triggers and mailboxes
do not move with it to another machine: Boite removes them, and the mochi sets
them up again there, the mailbox on your card.

## Create your own Google client

Boite ships no Google client: you create your own, which only your Google
account can use. The mochi can do it for you (above); by hand:

1. Sign in to the [Google Cloud console](https://console.cloud.google.com/)
   with the Google account of the mailbox.
2. Open the [Personal mode page for a desktop client](https://console.cloud.google.com/auth/overview/personal?clientType=desktop).
   An app in Personal mode works only for your account, needs no review by
   Google and shows no "unverified app" warning. Name the project and the app
   (for example "Boite mail"), pick **Desktop app**, accept Google's terms and
   create it.
3. Copy the **Client ID** and **Client secret** Google shows, or download the
   JSON file. Keep them to yourself.
4. Turn on the Gmail API in that project: open
   [Gmail API](https://console.cloud.google.com/apis/library/gmail.googleapis.com),
   check that the new project is selected, and click **Enable**.
5. In Boite, click **Connect** on the Mail trigger and paste the **Client ID**
   and **Client secret**.

With Google Workspace, your administrator may block access by outside apps:
ask them to allow it. If your organization turns Mail triggers off, a lock
next to **Connect** says so.
