# Changelog

## 1.0.25

**Keep answers close to the math**

On desktop and the web, answers sit closer to the calculations they belong to. On a phone, the notebook fits the space above the keyboard.

**Find your way around Settings**

On wider screens, the list of sections stays in place as you scroll through your settings. On smaller screens, choose a section to give it the whole window.

**Organize pages without losing your place**

On desktop and the web, use the menu beside a page or folder to rename it or organize its contents without leaving the page you’re editing. Choose where answers appear on each page and sort individual folders A–Z on this device.

**Review a page before you switch**

Press Shift+Enter in Go to page to preview a result, then go back to your search. You can also check what you’re sharing or read a deleted page before restoring it.

**Choose which edits to keep**

When two edits overlap, compare them before saving your choice. Select Decide later to leave both versions available for review.

**See what’s saved and what’s synced**

Open Sync in Settings to set up a notebook or manage linked devices. On the web, you can tell when a page is saved in this browser even if it hasn’t reached your other devices.

**Update from your notebook**

When the update arrow appears, open it to see what’s new or choose Later. Omacus checks that your work is saved before restarting on desktop or reloading on the web.

**Keep your Sync key on Linux**

If Omacus can’t read your keyring while saving, it leaves your key alone. If this version stops while moving a key out of an older format, reopen Omacus to finish the move.

**Keep your notebook open when the device history is full**

If adding another device would make the history too large to reopen, Sync stops before changing your notebook. You can keep using it on your linked devices.

**Signed downloads for Mac**

Both the Apple silicon and Intel downloads are now signed with a Developer ID and notarized by Apple.

## 1.0.24

**Keep your place in the sidebar**

On desktop and on the web, including on your phone, the pages in view stay put when sync adds or moves pages above them.

**Stay on the page you chose**

On desktop, clicks, menu actions and open Delete and Handle dialogs still target the page you chose if sync changes the order. If that page disappears, the dialog closes without making a change.

## 1.0.23

**Pick up where you left off on long pages**

On desktop, a page reopens with your cursor in view, and Find takes you straight to a match. If you switch pages with a keyboard shortcut, the next keystroke goes to the new page.

**Less waiting as you type**

On desktop, letters and answers appear sooner when you have hundreds of pages. On the web, you can start typing while your pages sync, and on a phone you can tap the first line as soon as you choose a page.

**Copy the latest answer**

When you change a value on one page, answers that use it on another page update too. If an answer is dimmed, wait for it to finish calculating before you copy or print it.

**Compare more values with min and max**

Longer lists no longer stop the calculator, and percentages work inside each calculation. For example, `min(50 + 20%, 20 + 10%)` returns 22.

**Keep separate edits when you sync**

Deleting a line near the top of a long page no longer makes a change farther down look like a conflict. If two devices change the same line, you can keep editing other lines without losing the choice of which version to keep.

**Keep working offline on the web**

If an update stops halfway, you can still open the last complete version offline. The web app also keeps unsaved edits with the page you typed them on when you switch pages in another tab.

**Scan a code to set up sync on the web**

The Scan button works again in the web app. You can also enter the code by hand.

## 1.0.22

**Keep typing on the page you opened**

When another device moves or deletes a page above yours, Omacus keeps your page open and your cursor in place. On Linux, typing a number before you let go of the launch shortcut no longer switches pages.

## 1.0.21

**Scroll and find calculations more easily on desktop**

Long pages scroll more smoothly while Omacus looks up values under the pointer. Press Ctrl+F (Command+F on Mac) to find a word, then choose Edit match to select it on the page.

**Faster answers as you type**

Omacus reuses earlier calculations when you edit a long page. Pages that use values from other pages can now finish calculating without starting over between updates.

**Keep edits moving between your devices**

Reopen Omacus after working offline and your changes still sync, including pages you deleted or restored. If two devices change the same line, you can choose which copy to keep.

**Easier editing on a phone**

Editing a long page on the web now keeps the lines above and below the screen intact. On a phone, use the row above the keyboard to move between lines, copy an answer, or tap Done to read.

**Faster imports and saves for long pages**

Omacus spends less time opening a long page for the first time and saving edits as you type. Lines added on two devices stay separate when you save or choose between conflicting edits.

## 1.0.20

**Keep sync connected when reopening Omacus on Mac**
Omacus looks up your saved sync key in the macOS Keychain when you reopen the app, so your synced vault can show up again.

## 1.0.19

**Find words in the current page**
Press Ctrl+F (Command+F on Mac) to highlight matching text and move through it with Enter or Shift+Enter. Ctrl+J still jumps between pages, and the sidebar search filters page names.

**Steadier desktop navigation**
Local pages stay in place while sync runs. The desktop uses the same Inter typeface and clearer vault choices as the web app.

**A quieter page list, organized by vault**

Switch between your synced pages, pages on this device, or All pages from a compact sidebar. Search follows the selected vault, and Recently deleted keeps each vault’s pages together.

## 1.0.18

**Keep Recently deleted empty after syncing**

When you permanently delete a synced page, it stays out of Recently deleted on your other devices, even if they were offline.

**A tighter layout on the unfolded Duo**

In portrait the app and status controls share one row. In landscape the toolbar uses the space iOS gives it without adding a second gap beside the status strip.

## 1.0.17

**A better fit for phones and foldables**

Open pages to read, then tap to start typing, or change the default in Settings. Swipe to open or close your pages, expand Recently deleted when you need it, and keep the editor and page list above the keyboard while you type.

## 1.0.16

**Sync stays on after an update on Linux**

With many synced pages, Linux could lose part of the sync key in the keyring, and Sync then asked to set up again. Omacus now opens that key, keeps sync on, and saves it so the keyring has room. If a key ever does not open, Sync says so and offers Try again instead of setup.

## 1.0.15

**Behind-the-scenes improvements to how updates ship**

New versions spend less time getting ready for download.

<!-- internal -->

## 1.0.14

**Close desktop Settings with Escape**

Escape closes Settings and returns you to your page, even after you visit the Sync tab.

<!-- minor -->

## 1.0.13

**See what went wrong when setting up sync**

If the first upload fails, Omacus shows the reason on the setup screen and keeps your pages on this computer.

**Empty Recently deleted**

On desktop, you can permanently delete all the pages in Recently deleted on this computer at once.

**Restore a desktop backup**

In Settings, Restore backup opens a ZIP made by Export everything. Omacus asks before replacing your pages, folders, Recently deleted, and settings on this computer.

## 1.0.12

**Choose which pages join sync**

When setting up sync, you can bring existing pages into sync or keep them on this device.

**Deleted folders stay deleted**

When you delete a folder in the web app, sync keeps it deleted on your other devices too.

**A steadier Settings window and more reliable sync**

Desktop Settings stays in place, the recovery word check varies its questions and choices, and Linux can reopen the saved sync key.

**Start fresh on this device**

Reset app in Settings clears local pages, settings, and sync on desktop and web. Synced copies stay available on your other devices.

## 1.0.11

**Keep typing while your other device edits the same page**

A line from your other device no longer moves the cursor to the top of the page in the web app, and the letters you type while it arrives stay. Both devices keep both lines, on the desktop and on the web.

**A change shows up on an idle computer right away**

The desktop app picks up an edit from the web app in about a second when its window is left alone. It used to wait up to half a minute.

**Folders sync as you make them**

With sync on, a new folder shows in the sidebar right away, and a collapsed folder stays there. A folder you make, rename, or move a page into reaches your other devices without waiting for the next line you type.

**The approval shows up where you are looking**

When the other device types the code, the computer showing that code goes straight to the approval. The code no longer blinks while it waits.

**See when each device was last opened**

The list of phones and computers says when each other one was last opened: today, yesterday, 12 days ago, or over a month ago. A device left in a drawer may hold an old copy, and now you can tell.

**A narrow browser window is still a computer**

The web app says "this computer" on a computer however narrow the window is, and "this phone" only on a phone.

**Sync now**

The Sync card has Sync now, on the desktop and on the web. Sync still runs on its own. This is for when you want to be sure.

**A change from your computer reaches the browser sooner**

The web app picks up an edit from your other device in under a second. It used to wait almost a second before it looked.

**Turning sync off works after the page is reopened**

Turn sync off no longer says the copy is out of date when your other device changed something before you reopened the web app.

**Sync setup fits a narrow window**

On the desktop, the two setup choices keep their text inside the card, the recovery words stay inside the window, the words to pick wrap onto the next line, and each name lines up with its buttons.

**A second data folder leaves the first one signed in**

Turning sync off in a copy of Omacus that keeps its key behind a passphrase no longer removes the key the installed app keeps in your login keyring.

**Joining keeps the settings you already chose**

A phone or computer that joins your pages takes the theme, the lock time, and the short names already there. Its own defaults no longer replace them.

## 1.0.10

**Your page still opens after a damaged link**

A damaged share link no longer leaves the web editor blank. Your saved page opens normally, so typing keeps the text already there.

## 1.0.9

**A locked page still opens**

A page locked with a password still opens after this update. A page stored by sync still opens. The encryption of those pages is the same.

## 1.0.8

**Turn sync off says what the server said**

If the server answers, that sentence is shown, and the status does not say Not saved. Not saved is only when this computer gets no reply. A wrong clock says to set the time. Just turn off here keeps the pages on this computer.

## 1.0.7

**The web app can say Live**

The quick connection opens in the browser, so the status can leave Syncing and say Live. The Sync tab shows a short set code. The same code on both devices means they share one set of pages.

**A page on one device stays**

A folder, a page, or a Recently deleted page that is on one device stays when the other device syncs. Nothing already here is removed to match the other list.

**Close stays in reach**

On a wide window the Settings card stays below the top bar, so the title and Close can be pressed while Sync is open.

## 1.0.6

**Sync lives in Settings**

Sync opens in the Settings window, on its own tab. Turn on, join, approve, recover, the device list, and turn off are cards there. If this computer is paused, Sync stays in the sidebar, and the card offers Join again and Check again. When the list of phones and computers changes, a note says so. You can open it or dismiss it, and pages keep saving.

**Sync stays up when the quick connection drops**

Live means the quick connection is open. If that connection drops, pages still save and the status says Syncing. Offline means this device cannot reach your pages.

## 1.0.5

**A change shows up on your other device**

Edit a page here, and the other open app picks it up in about a second. The status says Live while that connection is up, Syncing while a save is going out, and Offline when this device cannot reach your pages.

**Folders, order, and Recently deleted stay together**

The sidebar on each device shows the same folders, the same order, and the same Recently deleted pages. A phone or computer that joins keeps that sidebar, not only the pages. A folder password travels with the folder. The short name you use in a reference stays with the page.

**The same settings on each device**

Theme, where answers sit, and how soon a locked page locks again follow you. Window size, the name of this device, and where the key is stored stay on this device.

**Approving a device finishes or says what happened**

Yes on the approval card finishes, or it tells you the code expired or the other device did not finish. It does not stay on Approving. After you say yes, this device shows Live again. The phone or computer that is waiting finishes joining once you say yes, and it shows Live while that sheet is still open.

## 1.0.4

**Sync keeps going when the key store is locked**

On a Linux computer, if the key store is running but not unlocked, sync asks you to set it up once. After that, Omacus does not ask for a password when the app opens. A passphrase is there if you want one instead. The window stays responsive, and approving a phone still finishes if the key needs to be saved again.

**A half-finished setup can start again**

Pages already on this computer stay. Sync can be set up again when an earlier try stopped before the key was saved.

**The word check uses real words**

The choices on the word check are recovery words. If they can't be loaded, the check stops and says so.

## 1.0.3

**Sync paused stays open**

If this computer cannot read the saved copy, sync says so and stays on. The status can be tapped, and it says what it means. Sync stays at the bottom of the sidebar, including while sync is paused. A computer that is still on its own list starts sending again. Join again is there when this computer is not on the list. Nothing already here is deleted.

**The recovery word you tap stays selected**

On the check, the word you tap is the one that stays marked.

**Pages from both phones stay**

A page that is on this phone and missing from the other list stays, and it is sent across. A page is removed only when a delete names that page. Removing more than two pages asks first. Two copies of Welcome to Omacus with the same text become one page.

## 1.0.2

**The phone offers the new version**

An installed copy notices a new version and asks before it reloads. The page you have open is saved first. Pages already on this phone stay on this phone.

**A page on one device stays**

A page that is only on this phone or computer stays, and the other side gets a copy. Deleting a page is what removes it. That page waits in Recently deleted, and Restore puts it back. A copy that would remove most of the pages here removes none.

**Sync is easier to reach**

A phone that asks to join opens the approval on its own. The recovery word you pick stays marked. Sync in the sidebar opens sync again. List changed can be tapped, and it names who joined and who left. That note does not stop a save.

## 1.0.1

**Sync on this computer**

Pages in the desktop app can sync with a phone. Turn on sync stays in this window. The server still cannot read the pages. The sync key stays in the system key store. On a Linux computer with no keyring, you choose a passphrase, and the key stays in a locked file on that computer. Copying the recovery words says that a clipboard history may keep them. Printing them, or writing them down, is safest. Quitting the app clears those words if they are still on the clipboard. Removing a phone or computer stops it from getting new pages. Pages it already saved stay readable on it. When that list changes, this window says so.

**A removed phone keeps its old pages**

Removing a phone or computer stops it from getting new pages. Pages it already saved stay readable on it. When that list changes, Omacus says so. The recovery words can put the list back.

A new invite code lasts 30 days unless a different day is set. Settings shows a build hash, and a public file lists every file in that web build. Copies from before 1.0 check a checksum only. This version checks a signature before it installs an update.

## 1.0.0

**Sync is here**

Sync is here: encrypted sync across your phones and computers, invite-only for now. Your pages are encrypted on your device, and the server cannot read them. [Sync](/sync/) explains how it works, and [Privacy](/privacy/) lists what is sent.

## 0.2.21

**Behind-the-scenes improvements**

Nothing you see in the app changed.

<!-- internal -->

## 0.2.20

**The page runs to the edges of the screen**

On iPhone, the sidebar and the page reach the top and the bottom of the screen. The version line and the last line stay above the home indicator. The top bar is a solid colour over the clock. In landscape, the collapsed sidebar buttons take a tap.

## 0.2.19

**The Home Screen app sits on the screen**

On iPhone, the page reaches the bottom edge, and the top bar is a solid colour. A closed pages list no longer leaves a shadow on the page.

## 0.2.18

**The Home Screen app fills the screen**

On iPhone, the top bar is a solid colour, the same as the page. The page and the sidebar reach the bottom edge. A screen reader note no longer shows on the page.

## 0.2.17

**Your pages open again**

The web app was stuck on Loading the engine. Your pages were still in this browser. It opens them again. If it cannot start, it lists the pages and can save a copy.

## 0.2.16

**Two edits of one line stay on the page**

When a page changes here and in another copy, lines that differ are kept together. When both copies changed the same line, Omacus asks you to pick one. A copy of the library is saved before this starts, and the pages stay as they are if that copy cannot be written.

## 0.2.15

**Keep a copy of everything**

Export everything in Settings saves your pages, folders, settings, and Recently deleted in one file. Locked pages are included, and they stay locked.

Exported pages have slimmer margins, so more of the sheet is the note itself. A code block sits with the text, in a monospace face, and a long line wraps instead of running off the page.

On a phone, the top bar matches the page, with no tint in the Home Screen app. Settings opens below the top bar, and the sidebar lists your pages cleanly. The privacy note is in About.

- Settings shows the hash of this web app. The same hash is on the release page, so you can confirm this copy matches the one that was published.
- A locked page is named Locked page in the list, and a reference to it stays locked until you open it.
- On iPhone, Add to Home Screen is offered as soon as the app opens.

## 0.2.14

**PDFs use the page better**

Exported pages have slimmer margins, so more of the sheet is the note itself. A code block sits with the text, in a monospace face, and a long line wraps instead of running off the page.

On a phone, the top bar matches the page, Settings opens below it, and the sidebar lists your pages.

## 0.2.13

**A clearer app on your phone**

The top bar is a solid strip, the sidebar shows the version and Settings, and the page menu only lists what you can do with that page.

- Locking a page asks you to choose a password, then locks it. Save that password in a password manager.
- Removing a lock asks for the password and keeps the page.

## 0.2.12

**The web app works offline**

The web app at app.omacus.com keeps working with no connection after the first visit, and a new version asks before it reloads so an unsaved edit is not lost.

- Opening omacus.com/app brings your saved pages along, then opens the app.
- Opening or switching a page no longer draws a frame around it.

## 0.2.11

**See every update in one place**

The updates page lists each version in plain words, newest first. What's new in the app opens the same page.

## 0.2.10

**A cleaner, calmer look**

The app and the website share one quiet look, in light and dark. Type, spacing, and colour come from the same choices, so a screen matches the site.

- Settings, About, and dialogs use the same frames and buttons
