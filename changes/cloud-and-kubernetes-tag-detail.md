Added

- Cloud tags now show the account and the region together, such as
  `prod · eu-west-3`, and the Kubernetes tag can show the context beside the
  namespace. **Cloud tags show** (account and region, account or region) and
  **Kubernetes tag shows** (namespace, context or both) on the Information tags
  page, or `cloud-label` and `kubernetes-label` under `presentation.tags`, choose
  how much each tag displays. Kubernetes keeps showing the namespace by default,
  and a cloud tag with only one part, or the provider's `default` account beside
  a region, looks as it did before. Each part is shortened separately so a long
  name never hides the other, the accessible name always keeps both parts, and
  local and SSH sessions read the same.
