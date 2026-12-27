# Document quality checklist

Use this checklist before sending a PDF generated with leanpdf, especially for invoices, receipts, reports and other documents that people may save or print.

## Check the content

- Confirm the title, recipient, dates, reference numbers and totals match the source data.
- Read the first and last page in full. Template errors often hide in headers, footers and totals.
- Check that long names, addresses and table values wrap without covering nearby text.
- Confirm that page numbers and repeated table headings appear where readers expect them.
- Search the PDF text for placeholder values, empty fields and raw template markers.

## Check the layout

- Open the PDF at 100 percent zoom and check margins, alignment and spacing on every page type.
- Look for orphaned headings, split rows, clipped images and blank pages.
- Test the longest realistic input, not only the sample data. Include long words and multi line addresses.
- Check charts and images for sharpness at print size.
- Confirm links open the intended destination and that link text still makes sense when printed.

## Check files and privacy

- Use a clear file name that does not expose private identifiers.
- Review document metadata before sharing. Remove author names, internal notes or source paths that recipients do not need.
- Confirm the file size is reasonable for email or upload limits.
- Keep the source HTML and data used for an important document so it can be regenerated and audited later.

## Automate the repeatable parts

For documents generated in a pipeline, add checks for page count, required text, forbidden placeholder text and file size. Keep a small set of visual examples that cover empty fields, long tables and page breaks, and review those examples after template or leanpdf upgrades.
