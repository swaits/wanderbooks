# Try Wanderbooks 0.1.2 with your assistant

Use the [published desktop preview](https://github.com/swaits/wanderbooks/releases/tag/v0.1.2)
and **made-up data only**. Try the app first without reading the source.
Note the first step where you have to guess. That's useful feedback even
if you get no further.

## Start in the right company

1. Quit the old app and [install 0.1.2](install.md). On a Mac, drag
   Wanderbooks into Applications, replace the old copy and open it there.
   If macOS can't verify the developer, stop and record the exact message.
2. On first launch choose **Set it up**, then **Start with a practice
   company** under **Your first books**. For a client without a setup
   button, choose **I'll use my own assistant**, then **Open the practice
   company**. Already have books? Choose **Not now** if asked to upgrade
   them. Under **Books → New books…**, make a fresh USD company with an unused short
   name like `studio-practice`, then open it with **+** beside the tabs.
   The [practice steps](practice.md) also work without the first-run guide.
3. In the new company choose **Books → Connect an assistant…**. For a
   client that runs a local MCP command, use **On this computer → Another
   assistant**. Have the person choose **Make the key** for this test
   company, configure the displayed name and command in the client, then
   restart the client. The key stays on the computer and allows posting.
   Keep Wanderbooks open. Claude Code and Codex also have setup buttons.
4. Have the assistant call `books.start`. Compare its book ID to the
   short name on the tab before sharing any file or changing anything.
   **Stop on a mismatch or unavailable MCP tools.** Report what you saw.
   Stay out of all existing companies and their folders.

## Try one expense

Ask the assistant to work only in the new test company. The viewer shows
the results. The assistant uses MCP for bookkeeping changes.

- Follow the [four practice steps](practice.md) with **Sample Studio**,
  checking starting at zero and a **$29 software subscription**. Check
  that the tab and prepared requests identify both Sample Studio and its
  short name. Before naming the company, the short name alone should show.
- Inspect the draft and its SAMPLE receipt. Check for a $29 debit to
  Software and a $29 credit to Checking. Cash and profit should still be
  zero. Show the preview and **wait for the person's explicit approval of
  that exact draft** before posting. Never approve your own work.
- After approval and posting, check expenses of $29, net income of −$29
  and checking of −$29. The trial balance should show $29 on each side.
  Check `books.start` again and explain any remaining reminders.
- If you make a second empty test company, compare the tabs and prepared
  requests. Switching tabs should leave the first connection bound to the
  first company. Confirm the second company still has no transactions.

## Check a card statement

In the first test company, make **2050 Sample Card** a liability and
**6100 Subscriptions** an expense. Use these three lines as a CSV file.

```csv
Date,Merchant,USD,Notes
2026-01-12,Example Hosting,32.00,Purchase
2026-01-13,Example Hosting,-7.00,Refund
```

1. Upload with `books.begin_upload` (purpose `import`) and run the upload
   command it returns. Call `books.preview_bank_csv` with that upload ID,
   bank account `2050`, default offset `6000` and the following mapping.

   ```json
   {
     "bank_account_code": "2050",
     "default_offset_code": "6000",
     "positive_purchases": true,
     "columns": {
       "date": "Date",
       "description": "Merchant",
       "amount": "USD",
       "extra_columns": ["Notes"]
     }
   }
   ```

2. Expect **$32 out, $7 in, net −$25**. Check the two directions and the
   original Notes. Preview should create no drafts. Show any uncertain
   matches and ask which rows to keep.
3. With approval to import both rows as drafts, call `books.import_bank_csv`
   with the same arguments, the current `preview_digest` and a fresh
   `request_key`. Check the two draft IDs and totals against the preview.
   Upload the same file again and preview it. Both rows should flag matches.
   Stop there on the second upload. **Do not import duplicates.**
4. Use `books.set_draft_line_account` to move just the purchase's expense
   line from `6000` to `6100`. Check that the draft ID and amount stayed
   the same. Preview again. Leave both card drafts unposted. Profit and
   checking should still match the first exercise.

## Check a partial reimbursement

Use a fictional member named Alex as the sole creditor of a new liability
called **Due to Alex**. Ask the assistant to draft a $100 supplies purchase
paid by Alex (debit Supplies, credit Due to Alex), then a $60 repayment
(debit Due to Alex, credit Checking). Attach SAMPLE evidence for each.
Show each preview and wait for the person's approval of each entry before
posting it. These are test records. Never initiate a payment.

Use `books.set_entry_settles` on the repayment to allocate $60 to the
purchase on that liability. Check the entry in the viewer, the
`books.reimbursements` report and its CSV export. All should agree on
**Alex, $100 paid personally, $60 reimbursed, $40 still owed**. Linking
the entries should leave all posted balances unchanged. If the evidence
is incomplete, report the uncertainty instead of guessing.

## Send back what happened

Include the OS, app version, assistant and time to the first reviewed
draft. Mark each exercise **passed**, **failed**, **blocked** or **skipped**.
For each problem, give the exact step, what you expected and what appeared.
Note any help, terminal commands or workarounds you needed. Distinguish
what a person saw from what the assistant verified. Omit private data,
keys, tokens, passphrases and personal file paths.
