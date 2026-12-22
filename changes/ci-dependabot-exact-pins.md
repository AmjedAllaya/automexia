Changed

- Dependabot no longer proposes the 20 exactly pinned Cargo crates, whose bumps
  could never pass the pin policy and failed every job of the grouped pull
  request, and it now opens one pull request for minor and patch releases and one
  per major release. A new check keeps the ignore list equal to the set of exact
  pins. See `docs/CI-ASSURANCE.md`.
