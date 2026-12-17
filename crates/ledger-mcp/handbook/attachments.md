# Attachments

- File a file once and link it wherever it is evidence (books.link_attachment, or link_to on books.attach_receipt and books.file_document): an entry (a file linked to an entry counts as its receipt), an account, an asset, a party, an invoice, a bill, a period, a payroll run, a schedule, a reconciliation, or the company.
- books.attachments lists a subject's files; books.unlink_attachment takes a link off with a reason.
- File documents under their kind (statement, contract, photo, warranty, import_source, formation, legal, tax, accounting, other).
- To keep the bank export, use a document upload and file it as import_source. Use a separate import upload for the same bytes. Pass its source_attachment_id to books.preview_bank_csv and books.import_bank_csv. The saved file must be current and match the upload byte for byte. A statement is separate evidence.
