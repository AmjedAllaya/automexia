Changed

- The runner capacity retry now also covers the weekly release train's Saturday rehearsal: when a rehearsal fails only because hosted jobs never received a runner, those jobs and the build's own final gates are re-run, within three attempts in total. The train's other jobs, a real failure, a fork run and publication are still never retried, and `AUTOMEXIA_CI_CAPACITY_RETRY=off` stops it as before.
