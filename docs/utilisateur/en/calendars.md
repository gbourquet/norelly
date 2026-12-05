# Managing your calendars

[← Back to contents](README.md)

This page explains how to organise your calendars: show them, create
them, import them, export them, find them on your other devices and
share them. To view and add your appointments, see
[Viewing your calendar](calendar.md).

Below the mini calendar, the **Calendars** list shows your calendars and
their colour: each appointment takes the colour of its calendar. They are
grouped by place: **On this computer** first, then each of your
addresses.

- **On this computer** always exists, even without an email address.
- Each of your addresses also has its own calendar, created when you add
  it.

## Showing or hiding a calendar

Each calendar has a **box in its colour**. Untick it: its appointments
disappear from view, without being deleted. Tick it again to see them
back.

## Creating a calendar

1. Click **New calendar**, below the list.
2. Give it a name (for example "Sports" or "Family").
3. In **Belongs to**, choose **On this computer** or one of your
   addresses.
4. Choose a colour, then click **Create calendar**.

![Creating a calendar: name, place, colour](captures/calendar-new.png)

Two calendars in the same place cannot have the same name.

## Importing a calendar

Leaving Gmail, Outlook, Apple Calendar or Thunderbird? Export your
calendar from that program (an `.ics` file), then:

1. Below the list of calendars, click **More…**, then **Import a
   calendar…**.
2. Choose the file.
3. In **Import into**, choose one of your calendars, or **A new
   calendar…** (give it a name and a colour).
4. Check what the import will do: appointments added, updated, or already
   there and left out. Click **Import**.

You can import the same file several times: appointments already there
are not added twice, and a newer version replaces the old one.

If the file also contains tasks, the same window offers them: in **Put
the tasks in**, choose the list that will receive them (**My tasks** comes
first). A file that contains only tasks is imported the same way, with no
calendar to choose.

## Adding a ticket or a programme received by email

A train ticket, a booking or a programme often comes with an attached
calendar file (`.ics`). In the message's list of attachments, that file
shows the appointment (or the number of appointments) and an **Add to
calendar** button:

1. Click **Add to calendar**.
2. Choose the calendar, or **A new calendar…**.
3. Click **Import**.

No reply is sent. Adding the same file twice does not create duplicates.

If the file would change appointments already in a calendar, the window
first offers **A new calendar…**; choose that calendar to see which
appointments would change. A file received by email only updates a
personal appointment (ticket, booking): it never changes an appointment
that has an organiser or guests (a meeting you organise, an invitation
you received, a programme), and never adds its own reminders.

## Renaming, changing the colour, deleting

Click the **⋯** button to the right of a calendar:

- **Rename…** or **Change color…** open the calendar window; click
  **Save**.
- **Delete…** asks you to confirm, and tells you how many appointments
  will be deleted with the calendar. This cannot be undone.

The main calendar of this computer and the one of each address cannot be
deleted: you can only rename them, change their colour or hide them.

## Exporting a calendar

To keep a copy of your appointments, or to use them in another calendar
(Google, Outlook, Apple…):

1. Click the **⋯** button to the right of the calendar, then **Export…**.
2. Choose where to save the file (it is named after the calendar and ends
   with `.ics`), then click **Save**.

Every appointment of the calendar is saved, even if the calendar is
hidden, with its repetitions, reminders and attendees. A message below
the list of calendars tells you where the file was saved. An empty
calendar is not exported.

## Subscribing to a published calendar

Public holidays, school holidays, games, a club's calendar: many sites
publish their calendar as a link, which often starts with `webcal://`.

1. Copy the calendar's link on the site.
2. Below the list of calendars, click **Subscribe to a calendar…**.
3. Paste the link into **Calendar link**. Give it a name if you like
   (otherwise the site's name is used) and choose a colour.
4. Click **Subscribe**.

The calendar appears under **On this computer**, with a small icon: it is
**read-only** and keeps itself up to date while Norelly is open. Its
appointments are shown like the others, but cannot be changed.

If the link does not lead to a calendar, the window explains why
(site unreachable, expired link, page that is not a calendar…) and
nothing is created.

In the subscribed calendar's **⋯** menu:

- **Refresh** updates it right away;
- **Rename…** and **Change color…** work as for your other calendars;
- **Unsubscribe…** removes it with its appointments, after you confirm.
  You can subscribe again later with the same link.

If an update fails (connection lost, site down), a warning icon says so
next to the calendar: the last version received stays on screen and
Norelly tries again a little later.

The link often contains a private access code: Norelly keeps it in the
system keyring, like the passwords of your accounts, and never shows it.
If the warning icon says the link cannot be found in the keyring,
unsubscribe, then subscribe again with the same link. Reminders set by
the site are not kept: a subscribed calendar never sends you
notifications.

## Finding your account's calendar on your other devices

If your mail provider offers an online calendar (the one on your phone
or on its website), Norelly can keep it up to date with your account's
calendar, both ways.

1. In the list of accounts, click **⋯** next to the account, then
   **Online calendar…**.
2. The server address and username are already filled in. Change the
   address if your provider gives another one. Leave **Use the same
   password as for mail** checked, or uncheck it to type an app password.
   If your account signs in through your provider (Google, Microsoft…),
   this box is not shown: type an app password.
3. Click **Find calendars**: your online calendars are listed, all
   checked, with your online task lists below them, checked too.
   Uncheck the ones you do not want.
4. Click **Link**.

Before sending your password to a server that is not one known for your
provider, Norelly shows you its name and waits for your approval. Click
**Send the password to this server** if you recognise it (the one given
by your provider or your company), otherwise **Don't send**: nothing is
sent to it, and Norelly tries the next address. If none is right, type
the address given by your provider and search again.

If you close the window or wait several minutes before clicking
**Link**, find the calendars again.

The server's main calendar becomes the account's calendar; the others
appear under the account. Those marked **read-only** can only be changed
on the server: a padlock marks them in the list, their appointments open
for viewing only, and they are not offered for a new appointment or an
import. Each checked task list becomes a new list in **Tasks** (see
[Keeping track of your tasks](tasks.md)).

Norelly then syncs on its own: at startup, every fifteen minutes and a
few seconds after each change. To sync right away, click **More…**
under the list of calendars, then **Sync now**. If an appointment was changed on both
sides, the most recent change wins. Without a connection, your changes
wait for the next sync.

To stop, open **Online calendar…** again and click **Unlink**: your
appointments and tasks stay in Norelly, nothing is deleted on the
server and the password is forgotten.

## Sharing a calendar

You can share an online calendar (the calendar of an account linked to
its online calendar, at Fastmail, iCloud, Nextcloud…) with someone else,
so that they can view or change it.

1. In the list of calendars, open the calendar's **⋯** menu.
2. Click **Share…**.
3. Enter the person's email address and choose **Can view** or **Can
   edit**.
4. Click **Invite**.

The calendar's server lets the person know. The window lists everyone
who has access, with their right and their answer (pending, accepted,
declined). To remove someone's access, click **Remove** next to them. To
change their right, invite them again with the other right.

If **Share…** does not appear, the menu gives the reason in its place:
the calendar is not online, someone else shared it with you (only its
owner can share it), its server does not allow sharing, or the server is
not answering for the moment. If the server still refuses the
invitation, a message explains it: often, the calendar was shared with
you and only its owner can share it.

## A calendar shared with you

When someone shares a calendar with you, the invitation appears under
the list of calendars, in **Calendar invitations**, with the name and
email address of the person inviting you (a name that looks like an
address is not shown: check the address). Click **Accept** to add it to
your calendars, or **Decline**.

Once accepted, the calendar appears under the account, and its
appointments arrive with the next synchronisation. If it is shared with
you read-only, you can view it but not change it.

## Importing an old calendar file (.vcs)

An old Outlook or an old phone sometimes exports its calendar as a `.vcs`
file. Norelly imports it like an `.ics` file: choose it the same way,
check the preview, then choose the calendar that will receive it.

- All-day appointments, repeats and reminders are kept.
- Tasks, guests and attachments are not imported.
- An appointment whose repeat has no equivalent in Norelly is not
  imported; the preview shows how many were left out.
- Importing the same file twice does not create duplicates.
