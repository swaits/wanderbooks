# Installing Wanderbooks

Choose your system's download on the [releases page](https://github.com/swaits/wanderbooks/releases).
For a desktop preview, follow the release notes to explore the sample company
without entering real financial data or connecting an assistant.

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
2. Open **Wanderbooks** from **Applications**. If macOS cannot verify the
   developer, first check the download's SHA-256 against the release. Only
   if you trust the download, follow [Apple's instructions](https://support.apple.com/en-us/102445)
   under **System Settings → Privacy & Security → Open Anyway**.
   Stop if macOS reports damage or malware.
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

## After it is installed

1. Explore **Juniper Studio** to inspect sample receipts and reports.
   To try your own example, choose **Set it up** for your first books.
2. If offered, choose **Start with a practice company**. This creates
   separate USD books with a name such as `practice-20261216`. If you
   already have a company or use an older build, choose **Books → New
   books…** or **Make the books** instead. Give the sample company a
   distinctive short name and choose its permanent currency.
3. Open the practice company's **Books → Connect an assistant…**. Choose a
   supported assistant and follow its steps. Desktop previews support a
   subset of connections. Check the release notes for your version.
4. Ask the assistant to tell you which company it can see. Check that
   answer against the tab before giving it any files. Ask it to draft a
   sample expense, attach a sample receipt and wait for you to review both.
   After you approve, the assistant can post if you gave it that permission.
   Use the viewer to check the entry and report. The
   [practice exercise](practice.md) shows exactly how a $29 expense
   affects cash and profit.

The [0.1.1 preview](https://github.com/swaits/wanderbooks/releases/tag/v0.1.1)
supports Claude Code and Codex. For the guided practice company or the
card CSV preview in the exercise, use a newer build from `main`.

Switching tabs changes what you see. An assistant already connected to
another company keeps its existing permissions. Review or revoke them on
that company's **Assistants** page. Information the assistant reads may go
to its provider. Computer-wide file access granted to an assistant is
separate from its Wanderbooks permissions.

`wanderbooks serve` (a server with no window, for another computer) is for
people who run it themselves: see `deploy/README.md`.
