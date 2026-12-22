Changed

- The Linux visual baseline job builds its image comparator optimized (the
  comparisons are integer pixel checks, so verdicts are unchanged), and its run
  now also records, for the capture and comparison stages, the summed command
  time, the CPU time those commands used and the CPU time the hypervisor took
  from the machine, so a slow or poorly scaling run can be explained from its
  own summary. See `docs/CI-ASSURANCE.md`.
