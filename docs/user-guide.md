# Register user guide

How to set Register up, invite people, and work with it day to day. The screenshots show the
app with made-up projects.

> **Using version 0.1.0?** Add one project at a time, wait for each transfer to finish and
> download into an empty folder. [Install the latest version manually](#updating-register)
> to compare existing folders and reconnect missing or renamed folders.

- [The words Register uses](#the-words-register-uses)
- [Installing](#installing)
- [Setting up a register](#setting-up-a-register)
- [What it costs](#what-it-costs)
- [Inviting people](#inviting-people)
- [Joining a register](#joining-a-register)
- [Everyday use](#everyday-use)
- [When two people change the same project](#when-two-people-change-the-same-project)
- [Going back to an earlier version](#going-back-to-an-earlier-version)
- [The trash](#the-trash)
- [Backups](#backups)
- [When access stops working](#when-access-stops-working)
- [Updating Register](#updating-register)

## The words Register uses

- A **register** is a set of projects you share with the same people. On your computer it is one
  folder.
- A **project** is a folder inside it, such as one Ableton Live project. Everything in that folder
  is versioned together.
- A **version** is the project as someone shared it, with a number, their name and a note.
- The **owner** set the register up and pays for storage in their own Google Cloud or Amazon
  Web Services account. Everyone else is a **member**.

## Installing

Download Register from the [releases page](https://github.com/mcschmitz/register/releases):
the `.dmg` for macOS 12 or later (one app for Apple silicon and Intel), or the `-setup_unsigned.exe` for
Windows 10 and 11, 64-bit. The Windows installer needs no administrator rights.

The installers are not signed yet, so your system asks once before the first start:

- **macOS** says Apple could not verify Register. Choose *Done*, open *System Settings → Privacy
  & Security*, scroll down and choose *Open Anyway* next to the message about Register, then
  confirm with your password.
- **Windows** may say the file isn't commonly downloaded, then shows "Windows protected your PC".
  Choose *More info*, then *Run anyway*. Windows 11 with Smart App Control turned on blocks
  unsigned apps completely.

## Setting up a register

The files can be kept with Google Cloud or with Amazon Web Services, in an account of your own.
You choose in the first step. [Compare costs](#what-it-costs) before you start.
If you go back and change your choice, Register forgets the
command and any code you checked. Follow the steps for the new provider and check its code
before you continue. This leaves any storage you already set up in place.

If you go back while Register is creating a register, it can still finish. When it does,
the register appears in your list. You can keep working on the next setup with the code
and folder you chose for it.

### With Google Cloud

You need a Google account and a payment method such as a card. Google asks
for one even when you stay within its free allowance. Some company Google accounts are not
allowed to create the key Register needs; the setup tells you if yours is one of them.

<img src="images/setup.png" width="560" alt="The first step of Create a register: where to keep the files, what you need and what it costs">

Choose **Create a register**. Register walks you through five steps:

1. **Before you start**: choose where the files are kept, and see what you need and what it
   costs (see below).
2. **Open Google Cloud** opens a Google page called Cloud Shell in your browser. Sign in if it
   asks. If you have never used Google Cloud, Google first asks you to accept its terms.
3. **Run the setup**: copy the command Register shows, click into the dark panel at the bottom
   of the Google page, paste it and press Enter. It asks where to keep your files: type the
   number of the place closest to you and the people you share with. If Google needs a payment
   method, it shows a link; add one and paste the command again. After a minute or two it shows
   a long setup code.
4. **Paste the setup code** into Register. Keep this code to yourself: anyone who has it can
   reach everything in your storage.
5. **Name it and choose a folder**: the register's name, your name as the others will see it,
   a folder on this computer, and how long projects stay in the trash.

### With Amazon Web Services

You need an Amazon Web Services account with a payment method, on Amazon's paid plan. Amazon
closes accounts on its free plan after six months and deletes what they hold, so the setup stops
on one before making anything. Switching to the paid plan costs nothing by itself.

<img src="images/setup-amazon.png" width="560" alt="The first step of Create a register with Amazon Web Services chosen: what you need, what it costs and what to know">

Choose **Amazon Web Services** in the first step. The steps are the same, at Amazon:

- **Open Amazon Web Services** opens an Amazon page called CloudShell. Sign in with the
  account's email address and password, or as someone allowed to manage it. If Amazon shows a
  welcome message, close it.
- **Run the setup**: paste the command into the dark window on that page and press Enter, then
  type the number of the place to keep your files. After a minute it shows a setup code that
  starts with `register-setup2-`.

Keep the window open until you have copied the code. If it closes before the code appears,
the command tries to remove what it just made. Run the setup again to get a new code.

**What is different.** Files deleted or replaced in the storage can be brought back for 7 days.
Amazon storage keeps no record of who changed which file: Register shows who shared each version,
but if files are changed outside Register, nothing tells you by whom.

On the command line, `register setup-storage amazon` shows the command and `register create`
takes the setup code. To name this computer, add `--computer "Studio laptop"` to
`register setup-storage amazon`, `register open-as-owner --steps --provider amazon` or
`register replace-owner-access --steps`. Register trims spaces at both ends and leaves the
computer unnamed if the name is blank. The name can take up to 100 bytes. Letters with
accents can take more than one byte.

## What it costs

Register is free. The storage provider bills the owner for everyone's use. Members pay
nothing. These estimates use December 2026 prices in US dollars,
before taxes or promotional credits. Assume 50 GB in standard storage for a month, 50 GB
downloaded to the US, 25,000 requests to upload or list files and 10,000 to read them.

| Provider and region | With all monthly allowances available | With allowances already used |
| --- | ---: | ---: |
| [Google Cloud](https://cloud.google.com/storage/pricing) in Iowa (`us-central1`) | $1.00 | $7.13 |
| [Amazon S3](https://aws.amazon.com/s3/pricing/) in Northern Virginia (`us-east-1`) | $1.28 | $5.78 |

Both providers cover the first 100 GB of qualifying downloads in this example.
Google also covers 5 GB of storage, 5,000 uploads or listings and 50,000 reads.
Other projects can use up these allowances. Amazon shares its
[download allowance](https://aws.amazon.com/about-aws/whats-new/2021/11/aws-price-reduction-data-transfers-internet/)
across services. The last column assumes the first paid rates still apply.

Prices vary by region and where people download files. For rates and limits, see the
[Google Cloud breakdown](../setup/google/README.md#what-it-costs) and
[Amazon Web Services breakdown](../setup/amazon/README.md#what-it-costs).

## Inviting people

Open **People** and choose **Invite someone**. Enter the person's name, as the others will see
it, and leave **Protect it with a passphrase** on.

<img src="images/invite.png" width="480" alt="An invite for Robin, with buttons to copy the code or save it as a file, and its passphrase">

Send the invite code by message or as a file, and the passphrase a different way, for example
by reading it out on the phone. The passphrase is shown only once. Whoever has both can join as
that person and see everything in the register, until you remove their access. A saved invite
contains the same access code. Keep it outside shared folders, including the register itself.

To take someone's access away, choose **Remove access** next to their name in **People**.
It can take time for the change to reach every connection. On Amazon Web Services an open
connection can still read files for more than a minute. Files they already have stay on
their computer.

## Joining a register

Choose **Join with an invite code**, paste the code and the passphrase, and choose **Check the
code**. Check the register, where its files are kept and the name you'll join under. Join only
if you expected an invite to that register from someone you know.

<img src="images/join.png" width="560" alt="An invite code checked: it joins Spring Catalogue as Mia">

Then choose a folder on this computer and join. If joining fails, you can try again with
the same invitation. **Back** and **Use another code** clear the preview. If Register asks
you to check again, choose **Use another code** and paste the code and passphrase again.

**If you already have the project.** When you have been passing copies around, you may already
have a folder with a shared project's name, say "Project A". Put it inside the register's folder
(or choose the folder that holds it as the register's folder). Register never takes it over on
its own: the project shows as not downloaded, and its page says that a folder of that name is
already here. Choose **Compare with the shared version**. Register reads every file once, with a
progress bar (**Stop comparing** leaves the folder as it was), and shows:

- files that are **the same** as the shared version,
- files **only in the shared version**, which are added to your folder,
- files **only in your folder**, which stay as they are and become your changes,
- files that are **different**, where you choose what to keep for each, as when two people
  changed the same file (see below).

Nothing changes until you choose **Use this folder**. If anything in the folder changed after
the comparison, nothing is used and Register asks you to compare it again, so your choices only
ever apply to what you saw. Files you already have are not downloaded again, even under another
name. Afterwards the project is on this computer at that version, and
what is only yours shows under **Your changes**; share it when you want the others to have it.
Live Sets change every time they're saved, so a set is usually different even when the music is
the same: keeping both leaves two sets side by side, and you remove the one you don't need. When
nothing in the folder is part of the shared version, Register says so: if it's another project
with the same name, rename your folder and download the shared one instead. Files that would
not share cleanly, such as a shortcut, are listed on the project's page and must be sorted out
first. On the command line,
`register compare "Project A"` shows the comparison and `--use` carries it out.

## Everyday use

The list of registers shows, under each register's name, where its files are kept, such as
"Google Cloud · register-harbour-lane-k3x9": the storage provider and the name of the storage
space. The register's own screen shows the same next to its name, for the owner and for
members alike. In the trial, a register says that its files stay on this computer.

<img src="images/registers.png" width="560" alt="The list of registers: Harbour Lane Studio kept with Google Cloud and Lena's Short Film kept with Amazon Web Services">

![The project list with a project selected: a newer version is waiting and someone is working on it](images/hero.png)

Open a register to see its projects, sorted by what needs you:

| The list says | What it means |
| --- | --- |
| **Your changes** | You changed files since your version. Nobody else has these yet. |
| **New version** | Someone shared a newer version than the one in your folder. |
| **New version + your changes** | Both. Get the latest first; your changes stay. |
| **Up to date** | Your folder matches the latest version. |
| **Not downloaded** | Use **Download** to get the project. If you already have a folder, you can compare it first. |
| **Folder unavailable** | A link is in the way. Put the real folder back before continuing. |
| **Folder missing** | Register can no longer find the folder under its previous name. |
| **Folder is back** | Compare the folder with the version you had before using it again. |

A dot under a project means someone else is working on it and hasn't shared yet.

**Adding projects.** Put the folder inside the register's folder, then choose **Add project**,
tick the folders and write a note for their first version. Folders whose files need attention
first, such as a file with a name some computers do not allow, are marked and left out until
that is sorted out.

**Sharing your changes.** Choose the project, then **Share changes**. Register lists what
changed; write what you did, so the others know what's new.

<img src="images/share.png" width="480" alt="Sharing two changed files as version 4 with a note">

**Getting the latest version.** Choose **Get latest**. Register shows what comes in and what
stays before it changes anything.

**Downloading a project** that is not on this computer: choose it and **Download**.

**Renaming and moving.** Renaming or moving files inside a project is an ordinary change: share
it like any other, and files Register already has are not sent again. Don't rename a project's
own folder or move it out of the register's folder: Register finds each project by its folder
name. In **0.1.0**, put it back under its original name before opening Register again. A
different folder with that name can look like changes to the project.

From **0.2.0** onwards, if Register notices the folder is gone, it shows **Folder missing**
under *Needs a look* and pauses work on the project. If you replace the folder between checks,
Register can still treat the replacement as your edits. Always check the list of removed files
before sharing. When Register reports a missing folder, you have several choices.

- If you renamed or moved the folder, give it its old name back inside the register's folder.
  When it is just as it was, Register picks the project up again, with any changes you had made
  in it. When it holds anything else, or Register can't tell without reading it, the project
  shows **Folder is back** and nothing in it is shared or changed until you choose **Compare with
  version …**. That makes sure it's the folder you mean before its differences count as your
  changes: Register reads the folder and compares it with the version you had. If it turns out
  just as it was, the project simply has its folder again. Otherwise you see what's the same,
  what's only in your folder (it stays, as your changes) and what's different: **Keep mine for
  all** keeps your version of every different file, as you would for your own folder with more
  work in it, or choose per file. For files the folder lacks you choose once for all of them:
  bring them back from that version, or keep them removed because you removed them on purpose;
  then sharing removes them for everyone. Nothing changes until you confirm, and nothing is
  sent. A folder may ask once for a comparison even though nothing in it changed, when you had
  just changed a file before it went missing; your change then shows as a different file, and
  **Keep mine for all** is the answer.

  On the command line, `register compare "Project A"` shows the comparison and, when the folder
  lacks files, a code for them. Then
  `register compare "Project A" --use --absent bring-back --missing CODE` brings them back, or
  `--absent keep-removed` keeps them removed. If the folder lacks other files by then, nothing
  changes and you compare again.
- If you renamed it and want to keep the new name, choose **Use another folder…** on the
  project's page and pick it (the one with the project's files comes first). Register checks it
  against the version you had, exactly as above, and then the project uses that folder on this
  computer. Only your folder is called differently: everyone else still sees the project under
  its name, and the list and the page show your folder's name next to it. On the command
  line, add `--folder NAME` to the `register compare` commands above.
- If you deleted it, or want a fresh copy, choose **Download again** on the project's page. The
  latest version goes into a new folder with the project's name; nothing else is touched, so a
  renamed copy stays as it is.

Until then, *Add projects* offers the renamed folder like any new folder, and says when it holds
the files of a project whose folder is missing, with **Use it for …** to give it to that project.
Adding it instead would share the same files a second time, as another project. Renaming the register's folder itself is fine; see
[When access stops working](#when-access-stops-working).

**Freeing up space.** **Free up space** removes a project's files from this computer. They stay
in the register, and you can download them again. Changes you haven't shared are kept under
[Backups](#backups).

**While Register works.** Adding, sharing, getting the latest version and downloading run in the
background: you can keep working, and each project shows how far it got. When something fails,
the project says so and offers to try again.

<img src="images/progress.png" alt="One project being sent with 777 MB to go and about 2 minutes left, two more waiting their turn">

**Notifications.** Register tells you when someone shares a new version of a project you have,
and when you start changing a project someone else is already changing. While its window is in
the background it uses your system's notifications too; you can turn those off in **Settings**.
Register checks for news about once a minute while open, so it can take a minute or two to
notice.

**What a version does not keep.** A version holds each file's name and content, nothing around
it. Empty folders, a file's *runnable* setting, tags and other extra information your system
attaches to a file, and dates do not travel. So after a download:

- An empty folder you want the others to get needs a file in it.
- A script you run from a terminal needs to be made runnable again.
- A file's original dates are not kept; it shows roughly when it arrived on your computer.

Changing only one of these on a file does not count as a change, so there is nothing to share.

**Ableton Live projects.** Register leaves out the files Live makes again by itself (`.asd`
analysis files and Live's own backups) and warns before sharing when a set uses samples that are
missing or lie outside the project folder, because the others would not get them. Use *Collect
All and Save* in Live to copy them into the project. The project also shows which Live version
saved each set: Live cannot open a set saved by a newer version.

## When two people change the same project

<img src="images/activity.png" alt="A notice that Sam is also changing Midnight Drive, and the project list">

If you start changing a project that someone else is changing too, Register tells you. The same
goes for your own changes not yet shared from another computer, which Register calls "your other
computer". Whoever shares second is asked to get the other version first. Files only one of you changed are simply
combined. For a file you both changed, you choose:

<img src="images/clash.png" width="480" alt="Choosing between keeping both, keeping mine or using the other person's file">

- **Keep both** (the safest): their file keeps the name, yours stays next to it with
  "(conflict, your name, date)" in its name. If one of you removed the file, the other
  person's file keeps its original name.
- **Keep mine** keeps your change, including a removal.
- **Use theirs** applies their change, including a removal. Register saves any unshared
  file it replaces or removes under [Backups](#backups).

Then share again. To avoid this, tell each other who is working on what; the dot in the project
list helps.

## Going back to an earlier version

Every version is listed under the project with who shared it, when, and their note. Choose
**Restore** next to one. Register shows what will change in your folder, then makes it match that
version. If the result differs from the latest shared version, Register shares it as a new
version. Earlier versions stay in the history until the project is erased.

<img src="images/restore.png" width="480" alt="Restoring version 4, with the files that will change">

Restoring replaces changes you haven't shared. Share them first if you want to keep them in the
history; otherwise you'll find them under [Backups](#backups).

## The trash

**Move to trash** takes a project out of everyone's list. It is not deleted yet: anyone in the
register can open the trash and choose **Put back**. Files on each computer stay until that
person frees up the space.

<img src="images/trash.png" alt="A project in the trash, with the date it will be erased and a Put back button">

A project is erased for good when its time in the trash runs out: 30 days, unless the owner
chose another time, from a week to a year, or **Never erase automatically**, in the register's
**Settings**. A change
applies to projects moved to the trash from then on. The owner can also erase a project at once
with **Erase now…**.

If a project was erased by mistake, the owner has 7 days to bring it back. Have everyone
quit Register first. Follow the steps for
[Google Cloud](threat-model.md#undo-a-wrong-erase-or-a-deletion) or
[Amazon Web Services](../setup/amazon/README.md#deleted-and-replaced-files).

## Backups

Register never throws away work that exists only on your computer. When it replaces or removes a
file whose changes nobody else has, it puts the file under **Backups** first. Open **Backups** at
the bottom of the project list to find them, show them in your files, or remove them once you
are sure you don't need them.

<img src="images/backups.png" width="560" alt="Backups: two files from Glasshouse Rebrand and an unfinished download">

**Unfinished downloads** are files a download or update fetched before it was interrupted. Doing
it again uses them; removing them only means they're downloaded again.

## When access stops working

**You moved or renamed the register's folder, or the drive is not connected.** The list of
registers shows it as not found. Connect the drive, or choose **Find it…** and pick the folder
where it is now.

**You are a member and Register says this computer no longer has access** (the owner removed
it, or the system lost the saved key): ask the owner for a new invite code and choose **Join
again with a new invite code…** next to the register. Check the name you'll use before
choosing **Join again**. You keep your folder and its files.

**Register says your access isn't active yet.** After you join or replace owner access, the
online storage can take some minutes to let you in. Leave the window open: Register keeps
trying. If it still can't get in after ten minutes, it says that the storage refused your
access and offers the way back: a new invite code for members, **Replace owner access** for
owners.

**You lost a computer or a setup code may have leaked.** Act right away.

- [Google Cloud](threat-model.md#replace-the-owner-key) owners should follow steps 1 to 3
  to turn off the old access and check what changed before making a new code. Replacing the
  key alone leaves access it already got working for a while.
- [Amazon Web Services](threat-model.md#lost-or-leaked-owner-access-on-amazon) owners should
  end owner access on all computers when making the new code, remove any unfamiliar members
  and add trusted computers again.

**You have the register's folder and need new owner access.** In **Settings** choose
**Replace owner access…**, or choose it next to the register in the list. Google Cloud always
ends all previous owner access. On Amazon Web Services choose **End owner access on all of
them** after a loss or leak. Choose **Keep their owner access** to add this computer when
you still trust all the others. Run the command Register shows in your provider's window.
Only paste a setup code you made yourself in your own account. Your projects and members
stay as they are.

If you see **Try again**, Register still has the code for this register. Choose **Use another
code** to replace it. Going back while Register is saving access lets it finish without
taking you away from the next screen.

When you replace owner access or open a register you own, Register checks that you can invite
people, see their names and remove their access. If Amazon asks Register to slow down,
Register waits and retries the affected check automatically. Leave the window open while
it finishes. If Amazon denies permission for any of these steps, Register refuses the new code.

If Register says the provider couldn't confirm that you can add and remove people, your
new access is still saved. To check it, invite someone temporary, keep the invite code to
yourself, then remove them. If this keeps failing, check the permissions on the account.

- On Google Cloud, follow step 3 of [Replace the owner key](threat-model.md#replace-the-owner-key).
- On Amazon Web Services, check that this computer is still in the register's owners group
  and that the group still has the [permissions set up for owners](architecture.md#amazon-s3).
  Review [recent account changes](../setup/amazon/README.md#who-changed-what).

**You are the owner and the computer that had the register is lost.** You can open your
register on another computer with a new setup code; nothing from the old computer is needed.
Follow the advice for your provider above. On Amazon the command in step 3 ends the old access.

1. Choose **Open a register you own** in the list of registers, and choose where its files are
   kept. With Amazon Web Services, also choose whether your other computers keep their owner
   access: end it after a computer was lost, keep it to add this computer next to them. Register
   suggests this computer's name for your other computers to show; change it if you like.
2. Read the warning. A setup code is your owner access: only paste one that you made yourself,
   in your own account. A code someone sent you can lead you into their storage. Unless you chose
   to keep it, making the code ends your owner access on every other computer.
3. Choose **Open Google Cloud** or **Open Amazon Web Services**, copy the command into the dark
   panel there and press Enter. It finds your Register storage, asks which register if you have
   several, shows the one it will use, and once you type `yes` prints a setup code. When your
   other computers keep their access, it prints the code without asking.
4. Paste the code and choose **Check the code**. Check the register's name and where it is
   kept. If you choose **Back** or **Use another code**, Register discards that check even if
   it is still running.
5. Choose who you are: your own name from the register's history, so the versions you shared
   stay yours, or **Someone new**. Choose a new folder on this computer, then open the register.
   Only the register shown can open. If asked to check again, choose **Use another code** and
   paste the code again.

<img src="images/own.png" width="560" alt="A setup code checked: it opens Riverside Sessions as its owner, and asks who you are and which folder to use">

If the app stopped while opening the register and it is missing from your list, choose
**Open a register you own** again. Check the same setup code and choose the folder you chose
last time. If this computer already saved the access, only the unfinished folder can be used.

The register opens with every project not yet downloaded. Changes that were never shared from
the lost computer are gone with it. If this computer already has the register, Register says in
which folder; use it from there.

On the command line: `register open-as-owner --steps` shows the command,
`register open-as-owner FOLDER --check` reads the code and shows the register and the names in
its history, and `register open-as-owner FOLDER --as ID` (or `--me NAME`) reads the code again
and opens the register.

**Using a register as its owner on more than one computer.** With Google Cloud this isn't
possible yet: getting a setup code for one computer ends the owner access of the others.

With Amazon Web Services each of your computers has its own owner access. Give each a
short name during setup so you can tell them apart. To add one, choose
**Open a register you own** on it and keep your other computers' owner access. The register's
**Settings** list them under **Your computers as owner**, with their names and when they were
added, and mark this one. Opening the list never deletes a computer's key.

<img src="images/computers.png" width="560" alt="Your computers as owner: Mia's MacBook Pro, this computer, and Studio iMac, each with the date it was added">

- **End…** next to another computer ends its owner access within a minute, for a computer you
  no longer use. For a lost or stolen one, replace owner access on all of them instead, since
  its access may already have been copied.
- **Stop using this computer** ends this computer's own owner access; your other computers keep
  theirs. The register stays in your list without owner access, where you can remove it. To use
  this computer as owner again, choose **Replace owner access…** next to it and keep your other
  computers' owner access.

On the command line, `register devices` lists the computers and `register end-device ID`
ends the selected computer's access. Using
`--keep-others` on `register open-as-owner --steps` and `register replace-owner-access --steps`
keeps your other computers' owner access.

## Updating Register

**Settings → About Register** shows your version and whether your copy checks for updates.
Copies that check announce new versions at the top of the window and install them only when
you agree. For 0.1.0 and other copies without update checks, download the installer for your
computer from the [releases page](https://github.com/mcschmitz/register/releases) and install
it over the old version. Your registers and projects stay in place.
