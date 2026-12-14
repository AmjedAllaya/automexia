Changed

- Refresh the Windows, Apple Silicon and Intel Mac visual references to the
  current Customizations and table presentation, and add a documented, validated
  refresh helper so future deliberate pixel changes are easy to review and apply.
  The helper writes only the platforms it is given, keeps unchanged receipts, stores
  every image once by digest, can optionally recompress new images losslessly and
  prune unreferenced ones, and never approves a baseline on its own.
