# Try your first expense

On first run, choose **Start with a practice company**. Connect an
assistant, then open the company. Its Overview has a **Practice** guide.
If you already have books, you can also follow these steps in a new,
separate company that you create for testing.

1. Check the short name in the tab. Ask the assistant to confirm the same
   short name with `books.start` and set up a sample studio with **1000 Checking**
   and **6000 Software**. The sample starts with zero cash.
2. Ask for a draft of a $29 software subscription paid from checking.
   Open Transactions and check the $29 debit to software and the $29
   credit to checking. Profit and cash are unchanged while it is a draft.
3. Ask for a sample receipt. Your assistant creates a text file headed
   SAMPLE with the date, amount and description, uploads it with
   `books.begin_upload` (purpose `receipt`) and links it with
   `books.attach_receipt`. Open the receipt on the entry. Your assistant can read
   the text with `books.get_receipt` and `view: "text"`.
4. Ask to preview the entry. Check the amount, direction, date and receipt.
   When you're satisfied, approve that exact draft in the conversation.
   Your assistant can now post with the reviewed preview. Check that
   expenses have risen by $29 and both profit and cash have fallen by $29.
   With no opening balance, checking shows −$29. Ask the assistant
   to explain any items left in Needs attention.

The guide prepares requests. With a running assistant they appear in its
input for you to review and send. Otherwise paste the copied request into
the assistant connected to this company. The buttons never send a request
or make a bookkeeping change. An assistant with posting permission can
post, so choose its permissions carefully. Switching tabs leaves existing
connections unchanged.

## Try a card preview without importing

In the same practice company, ask your assistant to do the following.
Replace the short name with the one in your practice tab.

> Check that `books.start` shows my practice book `practice-20261216`.
> Stop if it differs. In that book only, set up 2050 Sample Card as
> a liability if needed. Make a CSV from the three lines below. Preview
> it with `books.preview_bank_csv`, using `bank_account_code` 2050 and
> `default_offset_code` 6000. Map Date, Merchant and USD. Keep Notes
> visible. Purchases are positive in this file. Show which way each
> row moves, the suggested categories, totals and any possible matches.
> Stop after the preview. Do not import or post anything.

```csv
Date,Merchant,USD,Notes
2026-01-12,Sample Software,29.00,Purchase
2026-01-13,Sample Software,-29.00,Refund
```

Expect $29 out for the purchase, $29 in for the refund and $0 net.
The assistant should use `positive_purchases: true`. Reversing both
directions also gives $0 net, so check the two rows individually.
The preview creates no transactions.

## How the guide stays separate

The app makes new USD books with a short name like `practice-20261216`
and records their random book ID in the viewer preferences only after
creation succeeds. A reused name or folder cannot turn another company
into a practice company. The guide checks the current accounts, entries,
receipts and posting status to show progress. There is no automatic deletion.

Juniper Studio remains a read-only tour. Its data is separate from this
exercise. The assistant can send the information it reads to its provider,
so use only made-up data while learning.
