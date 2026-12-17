# The practice company

A first-time person tries the whole loop on a clearly marked, separate,
disposable book, with no terminal: an assistant sets up made-up data,
drafts an example expense, files a sample receipt, and posts only what the
person has seen and approved. The Juniper demo (`--demo`) stays what it
was: a read-only tour, never an assistant's book.

## Contract

- **Made by the app, marked by the app.** The first-run page has "Start with
  a practice company". It asks the owner (the books server) for new books
  `practice-YYYYMMDD` (`-2`, `-3`… if taken) in USD, then records a
  `practice` mark beside the company's other viewer preferences
  (`company.<scope>.practice = 1`). A book is practice only by that mark,
  never by its name or contents. The server refuses an id that exists, so a
  real book is never reused, written over or deleted.
- **The viewer writes nothing.** The guide card on the practice company's
  Overview has four buttons. Each prepares a request for that company's
  assistant: in the dock's input when its assistant runs (focused, not sent),
  else on the clipboard. Nothing is sent or posted by the viewer.
- **Scope is stated.** Every request opens with "Use the Wanderbooks book
  <label>." (the unabridged label: name and id) and says it is a practice
  company, to work only in it and never in any other. The card says the
  assistant reaches just this company, that real companies are other tabs,
  and that switching means switching tabs.
- **Empty books say so.** A company with no entries shows "Nothing to check
  yet" (not "All clear") and "No entries yet" (not "No matching entries").

## The steps and their requests (existing tools only)

1. **Set up made-up data**: `books.start`, then a name and a few accounts; post nothing.
2. **Record an example expense**: a 29.00 USD software subscription dated
   today, `books.draft_entry`, a draft only.
3. **Attach a sample receipt**: the assistant makes a tiny plain-text file
   headed SAMPLE, begins an upload (`books.begin_upload`, purpose `receipt`),
   sends it with the `command` that returns, and files it on the draft with
   `books.attach_receipt`. No new MCP tool is needed: a file never passes
   through the agent's context (D-46), and the assistant creates and uploads
   a small file itself.
4. **Review and approve**: the person looks at the draft in the app; the
   assistant posts only after the person says, in the conversation, that they
   approve that exact draft.

A step's mark comes from the books (a chart or entry; an entry; a receipt on
an entry; a posted entry), never from a stored flag.

## Not covered

The synthetic end-to-end run with a real MCP client is the lead's. Whether
an assistant follows a request is the assistant's; the viewer only prepares
it. The viewer does not delete or clean up a practice book.
