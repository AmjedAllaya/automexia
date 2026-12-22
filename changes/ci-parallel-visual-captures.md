Changed

- The Linux visual baseline now runs its independent capture tests and its image
  comparisons several at a time, using the parallelism measured on the runner
  (`tools/ci/visual_quality.py --jobs`, default 1), instead of one at a time, and
  records per-stage timings in its summary. The evidence, comparison rules,
  baseline and deadlines are unchanged. See `docs/CI-ASSURANCE.md`.
