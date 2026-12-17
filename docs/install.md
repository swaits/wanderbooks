# Installing Wanderbooks

Choose your system's download on the [0.1.2 release page](https://github.com/swaits/wanderbooks/releases/tag/v0.1.2).
Quit any earlier copy and let it finish closing before installing.
**Use only sample data in this preview.** You can
[try a draft with an assistant](#try-a-draft-with-an-assistant) or
[explore Juniper Studio](#explore-juniper-studio) on your own.

Wanderbooks is free and open source. You can view the demo without an
account. Your assistant provider may charge separately for a subscription
or usage. Wanderbooks records bank and card activity from your files.
It cannot hold funds, pay a bill or transfer money.

On the desktop, the viewer shows the books you open in tabs. A connected
assistant reads and changes a company's records through MCP while that
company is open, subject to its permissions. The viewer has no entry
editor or posting controls. Closing the window closes the desktop server.
A separately hosted server has its own lifetime.

## Windows

1. Download `Wanderbooks-…-windows-x64-setup.exe` and double-click it.
   The installer runs under your own account without administrator access.
2. [Microsoft SmartScreen](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation)
   may warn about an unrecognized app. Only if you trust the download and
   have checked its SHA-256 against the release, choose **More info** and
   **Run anyway** if available. Stop if Windows reports malware or blocks it.
3. Open **Wanderbooks** from the Start Menu. The first time, it makes your
   books' folder and helps you connect your assistant.
4. To update, run the newer installer over the old one. To remove it, use
   Settings, Apps, Wanderbooks. Neither touches your books.

Where things are: the program is in `%LOCALAPPDATA%\Programs\Wanderbooks`; your
books, keys and backups are in `%LOCALAPPDATA%\wanderbooks`.
Backups need nothing installed: choose a backup folder in Wanderbooks
(another disk, or a folder your cloud drive keeps in sync).

## macOS

1. On macOS 12 or newer, download `Wanderbooks-…-macos-universal.dmg`
   (Apple silicon and Intel). Open it, drag **Wanderbooks** onto
   **Applications** and eject the disk image.
2. Open **Wanderbooks** from **Applications**. The 0.1.2 app and disk
   image are signed with Developer ID and notarized by Apple. [On first
   launch](https://support.apple.com/en-us/102445), macOS may ask you to
   confirm opening a downloaded app. If macOS
   cannot verify the developer or reports damage or malware, stop and
   report the exact warning. Leave Gatekeeper enabled.
3. To update, quit Wanderbooks and drag the newer app over the old one. To
   remove it, drag it to the Trash. Neither touches your books.

Your books, keys and backups are in `~/Library/Application Support/wanderbooks`.
Backups need nothing installed: choose a backup folder in Wanderbooks
(another disk, or a folder iCloud, Dropbox, OneDrive or Google Drive keeps in
sync).

## Linux

Use the package for your system from the release page: the `.deb` (Debian,
Ubuntu), the `.rpm` (Fedora), the Arch package, or the AppImage (one file: mark
it executable, keep it where you put it, and run it). Open **Wanderbooks** from
the menu. To update, install the newer package, or replace the AppImage. Your
books are in `~/.local/share/wanderbooks` and are never touched by a package.
Backups need nothing installed: choose a backup folder in Wanderbooks
(another disk, or a folder your sync program keeps).

## Try a draft with an assistant

**First launch.** Choose **Set it up**. Set an owner passphrase or choose
**Not now**. Under **Your first books**, click **Start with a practice company**.
This creates separate USD books with a short name like `practice-20261216`.
Choose **Connect Claude Code**, **Connect Codex** or **I'll use my own assistant**.
Click **Open the practice company**. The four steps on Overview prepare
requests for you to review and send.

**Already have books?** If asked to upgrade existing books, choose
**Not now** for this exercise. Choose **Books → New books…**. Pick an unused short
name like `studio-practice`, choose **USD** and click **Make them**. The currency
is permanent. Click **+** beside the tabs and select that company. Follow the
[same exercise](practice.md) by hand. The on-screen guide appears only in
books created with the practice button.

**Connect from an open company.** Choose **Books → Connect an assistant…**.
Claude Code and Codex have setup buttons. For a different client that can
launch a local MCP server, find **On this computer → Another assistant**.
Choose **Make the key** for this test company, add the displayed name and
command to your client's local MCP settings, then restart the client.
The command reads the key locally. Keep the key private. This connection
can read, draft and post in the selected company.

Keep Wanderbooks open. Ask the assistant to call `books.start` and read
back the short name. Stop if it differs from the tab. Try the
[$29 expense and sample receipt](practice.md). Tell the assistant to show you
the draft and wait for your explicit approval before posting. After posting, check
the amount and the change in the reports. To try more, use the
[bank import and reimbursement exercise](preview-retest.md).

Switching tabs changes what you see. An assistant already connected to
another company keeps its existing permissions. Review or revoke them on
that company's **Assistants** page. Information the assistant reads may go
to its provider. Computer-wide file access granted to an assistant is
separate from its Wanderbooks permissions.

Keep a verified backup before upgrading an older book. An earlier app
may be unable to reopen it after the upgrade.

## Explore Juniper Studio

Quit Wanderbooks, then run the line for your system. This opens a
separate read-only tour with sample receipts and reports. It starts
fresh each time. No assistant is required.

**Mac** — Terminal

```sh
open /Applications/Wanderbooks.app --args gui --demo --today 2026-03-18
```

**Windows** — press **Windows key + R**

```text
"%LOCALAPPDATA%\Programs\Wanderbooks\wanderbooks.exe" gui --demo --today 2026-03-18
```

**Linux** — Terminal, for an installed package

```sh
wanderbooks gui --demo --today 2026-03-18
```

For an AppImage, replace `wanderbooks` with the path to the executable
AppImage. Quit the tour and reopen Wanderbooks normally to create a draft
in a separate practice company.

For a server without a window, see the [self-hosting guide](../deploy/README.md).
