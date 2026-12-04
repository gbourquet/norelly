# Viewing your calendar

[← Back to contents](README.md)

The **calendar** shows your appointments in the same window as your
messages. It stays on your computer. You add your appointments there,
look at them, change them and delete them.

## Opening the calendar

At the top of the left-hand panel, there are three buttons side by side:
**Mail**, **Calendar** and **Tasks**. Click **Calendar**: the current week appears,
across the whole width of the window. Click **Mail** to go back to your
messages.

![The calendar: the current week, the mini calendar on the left](captures/calendar-week.png)

- Today is highlighted at the top of its column, and a **red line** marks
  the current time.
- Appointments that last **all day** (a birthday, a holiday) are in the
  **All day** band, above the hours.
- When two appointments happen at the same time, they are shown **side by
  side**.
- Rest the mouse on an appointment to read its full title, times and
  place.

## Changing week or day

At the top of the calendar:

- the **arrows** go to the previous or next week (or day);
- **Today** goes back to the period that contains today;
- **Day** shows a single day, **Week** the seven days, **Month** the
  whole month, **Schedule** the list of your upcoming appointments.

Norelly remembers your choice: the calendar opens again in the same view,
even after you quit Norelly.

![One day of the calendar](captures/calendar-day.png)

## Seeing the month

Click **Month**: the whole month is shown, week by week. The arrows go to
the previous or next month.

![The month in the calendar](captures/calendar-month.png)

- Each day shows its appointments, with their time; appointments over
  several days form a coloured bar.
- When a day has too many appointments to show them all, click
  **+N more**: the whole day opens.
- Click the number of a day to show that day, or an appointment to open
  its details.

## Seeing your upcoming appointments

Click **Schedule**: your upcoming appointments are listed day by day,
starting today. Scroll down the list to see more, or click **Show more**
at the bottom. Click an appointment to open its details.

## Your tasks in the calendar

Your [tasks](tasks.md) with a due date appear in the calendar, on their
day and at their time, with a dotted border and a box to tick. Tick the
box when it is done; click the title to open the task. The **Tasks**
button, at the top of the calendar, hides or shows them again.

![The week in the calendar with tasks](captures/calendar-tasks.png)

![The schedule of the calendar](captures/calendar-agenda.png)
## Adding an appointment

There are two ways:

- **The quickest**: click in the grid, at the time you want (a "+" and
  the time follow the mouse). Type the title, then press **Enter** or
  click **Save**. The appointment lasts one hour. For an all-day
  appointment, click in the **All day** band of that day.
- **With all the details**: click **New event**, at the top left (or
  **More options** in the quick add).

![The dialog for a new appointment](captures/calendar-event-dialog.png)

In this dialog, you choose:

- the **title** and the **calendar** to keep the appointment in;
- the **start** and the **end**: the date and the time. Tick **All day**
  for a birthday or holidays: then choose the first and the last day.
  When you change the start, the end follows;
- the **time zone**, your computer's to begin with. For a trip that
  changes time zone, tick **Different time zone for the end**;
- the **location**, the **video call link** (the address of the online
  meeting, which starts with `https://`) and a **description**;
- **Busy** or **Free**: a "free" appointment does not make you
  unavailable;
- **Repeat**: **Every day**, **Every week** (on the same day), **Every
  month**, **Every year**, or **Custom…** to choose yourself (every 2
  weeks, on Tuesday and Thursday, until a date or a number of times);
- the **reminders**: a new appointment already has the reminder chosen in
  the settings (10 minutes before, to begin with). **Add a reminder** adds
  another one (1 hour before, 1 day before…), the cross next to a
  reminder removes it.

Click **Save**: the appointment appears in the calendar. If something is
wrong (the end is before the start, for example), a message explains it
and nothing you typed is lost.

## Creating an appointment from an email

Does an email suggest a meeting? Open the email, click **More…** then
**Create event** (or right-click the conversation in the list). The
calendar opens on the dialog for a new appointment, already filled in:

- the **title** is the subject of the email, without the "Re:" or
  "Fwd:";
- the **description** quotes the start of the email, with its sender and
  date.

Choose the day and the time (Norelly does not guess them from the text),
then click **Save**.

Later, the details of the appointment offer **Open the original email**
to read the email again. If the email has been deleted since, the details
say so.

## Receiving an invitation

Has someone invited you to a meeting from Gmail, Outlook, Teams or Zoom?
When you open their email, you see an **Invitation** card at the top: the
title of the meeting, its date and time (in your computer's time zone),
the location, the organizer and the guests with their answer. You are
listed with "(you)".

![The card of an invitation at the top of the message: title, date and time, location, organizer, guests, then the Accept, Maybe and Decline buttons](captures/invitation-card.png)

![The same card in dark mode](captures/invitation-card-dark.png)

The invitation is already in this account's calendar: it shows
**hatched**, waiting for your answer. If you already have an appointment
at the same time, the card says so ("At the same time as …").

![The calendar week: the pending invitation, hatched, next to an ordinary appointment](captures/calendar-pending-invitation.png)

If the card starts with a **warning**, be careful: the email was not sent
by the organizer of the meeting, or its sender is forged. Check with the
organizer before going any further.

Such a doubtful invitation does not go into your calendar by itself, and
neither does an invitation filed in **junk** or the **trash**: the card
offers **Add to calendar** if you want to put it there.

![A doubtful invitation: warning at the top of the card, "This event is not in your calendar" and the Add to calendar button](captures/invitation-card-warning.png)

The organizer's reminders are not kept: add your own in the appointment
details. They are kept when the meeting is updated.

The card's buttons (replying, proposing a new time, adding to or removing
from the calendar, accepting or declining a proposal) are also in the
message's **More…** menu, and each one has a keyboard shortcut, shown
when you leave the mouse on it (for example `Shift+A` to accept; see the
[cheat sheet](shortcuts.md#invitations)).

![The More… menu of an invitation message, with its actions and their shortcuts](captures/invitation-more-menu.png)

### A meeting moved or cancelled

When the organizer moves or changes the meeting, their new email has a
card marked **Updated** that says what changed (for example "Time
changed (was: …)"). Your calendar is already up to date: there is
nothing to do. If the time changes, answer again.

![The card of an update: the Updated mark and what changed, with the previous value](captures/invitation-update.png)

When the meeting is cancelled, it stays in your calendar, marked as
cancelled. Click **Remove from calendar** in the card to take it out.

If you had removed the meeting from your calendar, the card of an update
offers **Add to calendar**.

Only emails from the meeting's organizer change your calendar; an email
older than the version in your calendar does not replace it.

### Proposing a new time

The meeting doesn't suit you? Rather than declining, click **Propose a
new time** under the invitation card. Choose another day or other hours,
add a note for the organizer if you like, then click **Send proposal**.

Only the organizer receives your proposal. Your calendar does not change
until they move the meeting. The card reminds you of what you proposed
and, if the organizer declines, it says so.

## Inviting people to a meeting

In an appointment's window, type a name or an address in **Guests**:
Norelly suggests your contacts. Pick a suggestion, or press Enter.

As soon as there is a guest, **Send invitations from** shows the account
that sends the invitations (the calendar's account, which you can
change). Click **Save**: each guest receives an email invitation, which
they can accept from Gmail, Outlook or their calendar. A copy is in your
sent messages.

Later, if you add a guest, only that guest receives the invitation.

Some online calendars (Fastmail, iCloud, Nextcloud…) send invitations
themselves. For a meeting in such a calendar, the note under the account
says so: **Your online calendar will send each new guest an invitation
when you save**. Norelly then sends no email, so each guest receives the
invitation only once. The same goes for updates, cancellations and your
replies to invitations filed in that calendar.

### Finding a time when everyone is free

After adding the guests, click **Find a time**. Norelly shows the day of
the meeting, from 8 AM to 7 PM: one row for you, one row per guest, busy
times in grey and the meeting's time outlined.

Below, **Suggested free times** lists times in the week when everyone is
free, during working hours (Monday to Friday, 9 AM to 6 PM). Click a
time: the meeting moves there.

Your availability comes from your calendar. Your guests' comes from your
online calendar's server, if it is connected to this account and shares
it (often for colleagues in the same company). Otherwise, a guest's row
says **unknown** and Norelly suggests times based on yours only; a
message tells you why.

### Sending your availability by email

To offer times to someone, click **More…** below the list of calendars,
then **Send my availability…**. A new message opens with your free times in the week, day
by day. Change it if needed, add the recipient and send it.

## A proposal of a new time

You organise a meeting and a participant proposes another time? When you
open their email, the **New time proposed** card shows who proposes it,
the **proposed time**, the **current time** and their message if they
wrote one.

![The card of a proposal of a new time: proposed time, current time, message, and the Accept proposal and Decline buttons](captures/invitation-counter.png)

- **Accept proposal** moves the meeting in your calendar and sends the
  new time to all participants.
- **Decline** keeps the current time and lets the participant know.

Once you have chosen, the card says so. If the meeting has changed since
the proposal, the card says so and no longer offers to accept it. A
proposal that does not come from a participant of your meeting shows a
warning, without buttons.

## Following responses and notifying guests

When a guest accepts, answers maybe or declines, Norelly records it in
the meeting as soon as the response arrives. Click the meeting: its
details show how many answered ("Responses: 2 yes, 1 maybe, 1 no, 1
awaiting") and each guest's response.

If you change or delete a meeting you organize, Norelly asks **Notify
guests?**:

- **Save and notify** (or **Delete and notify**) sends the updated
  meeting to all guests, or its cancellation. A guest you removed
  receives the cancellation. If you changed the time (day, hours,
  repetition), everyone has to answer again: their responses go back to
  "awaiting". Changing the title, location or description keeps the
  responses.
- **Save without notifying** (or **Delete without notifying**) only
  changes your calendar.
- **Cancel** changes nothing.

For a repeating meeting, deleting a single date only cancels that date
for the guests.

## Replying to an invitation

Below the card, there are three buttons: **Accept**, **Maybe** and
**Decline**. One click is enough: your answer goes to the organizer, from
the account that received the invitation.

- To add a note, type it first in **Note to the organizer**.
- To answer without sending a message, uncheck **Let the organizer know**
  before clicking. The card shows the address your answer will be sent
  to.
- If the invitation looks suspicious (warning at the top of the card),
  **Let the organizer know** starts unchecked: check the address before
  ticking it.

An accepted invitation (or "maybe") stays in your calendar, no longer
hatched. A declined invitation is removed from your calendar. The
message's card keeps your answer highlighted, with your note; you can
change your mind by clicking another button: accepting a declined
invitation puts it back in your calendar.

If the invitation changes later, the update does not put a meeting you
declined back in your calendar: its card offers **Add to calendar**.

## Opening, changing or deleting an appointment

Click an appointment, in any view: its details open, with the day, the
times, the calendar, the location and the description.

- **Join video call** opens the video call link in your browser.
- **Edit** opens the dialog to change whatever you want, including the
  calendar.
- **Delete** asks for confirmation before deleting the appointment.
- **Send by email** opens a new message with the appointment attached
  (an `.ics` file): choose the recipients, then send. They can add it to
  their own calendar (Google, Outlook, Apple…). The message is sent from
  the calendar's address; for a calendar **On this computer**, from the
  address shown in your mail.

### An appointment that repeats

Its details say how it repeats ("Every week on Tuesday, 10 times", for
example). When you change or delete it, Norelly asks what it applies to:

- **This event**: only this date;
- **This and following events**: this date and all the later ones;
- **All events**: every date.

**Cancel** changes nothing. If you changed the repetition or the
calendar, only the last two choices are offered, because the change
applies to the whole series.

A repetition created in another application, which the choices of the
list cannot express, is kept as is: the dialog sums it up without
changing it.

## Being reminded before an appointment

When a reminder is due and Norelly is open, a notification shows the
title and time of the appointment, and the **Reminders** window opens.
For each reminder:

- **Snooze**: choose from the list when to be reminded again (in 5, 10 or
  15 minutes, in an hour or tomorrow);
- **Dismiss**: the reminder goes away;
- clicking the title opens the appointment (or the task, for a task's
  reminder).

**Dismiss all** clears them all. The **Reminders** button, at the top of
the calendar, opens this window again at any time.

Norelly only reminds you while it is open. Reminders that went off while
it was closed all appear together when it opens, in the **Missed
reminders** window.

To change the reminder of a new appointment, or have none: **Settings**,
**Reminder for a new event**.

## Moving an appointment or changing its length with the mouse

In the **Day** or **Week** view:

- **To move it**, click the appointment, keep the button pressed and
  drag it to another time or another day. A preview shows the new
  times. Release: it is saved, with the same length.
- **To change the end time**, move the mouse over the bottom of the
  appointment: a small line appears. Drag this edge up or down, then
  release.
- An all-day appointment is dragged the same way in the band at the top,
  from one day to another.

Times snap to the nearest quarter of an hour. Press **Esc** before
releasing to cancel everything. For an appointment that repeats, Norelly
asks the same question as for a change; **Cancel** puts it back in
place.

Rather not drag? Open the appointment, click **Edit** and change the day
or the times in the dialog.

## Going to a given date

The **mini calendar**, on the left, shows one month. Its arrows change
the month; click a day to show it (in the **Schedule**, the list starts
from that day). The days shown on the right are
highlighted in it.

## Finding an appointment

1. Click the **Search events** box, on the right of the calendar bar
   (keyboard: **/**).
2. Type a word from the title, the location or the description: the start
   of the word is enough, and accents and capitals do not matter (“dent”
   finds “Dentist”). Put several words in quotes to find them in a row.
3. The appointments found are shown in place of the calendar: **upcoming**
   ones first, from the nearest to the furthest, then **past** ones, from
   the most recent to the oldest. Each shows its date, and the colour and
   name of its calendar.
4. Click an appointment: the calendar opens on its day.

An appointment that repeats appears only once, on its next date (or its
last one, if it is over). Hidden calendars are not searched. The cross in
the box, or **Esc**, closes the search.

![Searching the calendar](captures/calendar-search.png)

## Your calendars

Below the mini calendar, the **Calendars** list shows your calendars and
their colour: each appointment takes the colour of its calendar. They are
grouped by place: **On this computer** first, then each of your
addresses.

- **On this computer** always exists, even without an email address.
- Each of your addresses also has its own calendar, created when you add
  it.

### Showing or hiding a calendar

Each calendar has a **box in its colour**. Untick it: its appointments
disappear from view, without being deleted. Tick it again to see them
back.

### Creating a calendar

1. Click **New calendar**, below the list.
2. Give it a name (for example "Sports" or "Family").
3. In **Belongs to**, choose **On this computer** or one of your
   addresses.
4. Choose a colour, then click **Create calendar**.

![Creating a calendar: name, place, colour](captures/calendar-new.png)

Two calendars in the same place cannot have the same name.

### Importing a calendar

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

### Adding a ticket or a programme received by email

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

### Renaming, changing the colour, deleting

Click the **⋯** button to the right of a calendar:

- **Rename…** or **Change color…** open the calendar window; click
  **Save**.
- **Delete…** asks you to confirm, and tells you how many appointments
  will be deleted with the calendar. This cannot be undone.

The main calendar of this computer and the one of each address cannot be
deleted: you can only rename them, change their colour or hide them.

### Exporting a calendar

To keep a copy of your appointments, or to use them in another calendar
(Google, Outlook, Apple…):

1. Click the **⋯** button to the right of the calendar, then **Export…**.
2. Choose where to save the file (it is named after the calendar and ends
   with `.ics`), then click **Save**.

Every appointment of the calendar is saved, even if the calendar is
hidden, with its repetitions, reminders and attendees. A message below
the list of calendars tells you where the file was saved. An empty
calendar is not exported.

### Subscribing to a published calendar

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

### Finding your account's calendar on your other devices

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

### Sharing a calendar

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

### A calendar shared with you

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

## Good to know

- Times are those of your computer: if you travel and change the
  computer's time zone, appointments are shown at local time.
- In English, the week starts on Sunday and times use the 12-hour clock.
- If an appointment cannot be shown, a banner says so above the calendar.
- On the keyboard, **Shift+C** opens a new appointment. Shortcuts: see
  the [cheat sheet](shortcuts.md#calendar).
