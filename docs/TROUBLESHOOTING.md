# Troubleshooting leanpdf

Use this guide when leanpdf fails to render a document, produces a PDF that looks wrong, or behaves differently between the Rust library, Python binding, CLI, and container service. Start with the smallest HTML file that still shows the problem.

## Record your setup first

Note the leanpdf version or commit, how you ran it, your operating system, and the relevant Rust or Python version. Keep the input HTML, CSS, fonts, and images that the document needs, and remove private content before sharing them.

## Rendering fails

1. Reduce the document to one page with plain text. If that renders, add styles, fonts, images, and layout features back in small groups.
2. Confirm that every referenced stylesheet, font, and image is available at the path leanpdf can access. A path that works in a browser may not resolve in the same way from a file, a library call, or a container.
3. Check the first error or warning in the output. Later messages often follow from an earlier missing resource or unsupported feature.
4. Compare the result with the examples in the `examples` folder to confirm that your installation and basic usage are sound.

## The PDF looks wrong

- Check page size, margins, and print styles before changing the document structure. Screen layout and paged layout can differ.
- Confirm that the intended font is available to leanpdf. A missing font can change line breaks and page breaks throughout the document.
- Test long words, tables, and images at their real size. Content that cannot break or shrink is a common cause of overflow.
- Render the same reduced example through another leanpdf entry point, such as the CLI instead of the Python binding. If only one route fails, include that difference in your report.

## Container or service problems

- Confirm that the input files are mounted or uploaded where the service expects them, and that the output location is writable.
- Check the service logs for the first error for the request, and note the time so that the log entry is easy to find.
- Test the same document locally if you can. That separates a rendering problem from a deployment, permission, or resource limit problem.

## Reporting a problem

Open an issue with the setup details above, a reduced HTML example, the command or code you ran, the expected result, and the actual result. Attach the generated PDF only when it contains no private information. For security problems, follow the process in `SECURITY.md` instead of posting details in a public issue.
