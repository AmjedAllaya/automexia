Changed

- The runner capacity retry now also re-runs the first-alpha release build when its only failures are hosted jobs that never received a runner, so a Sunday train run no longer needs someone to re-run a macOS job that lost its runner. The build gets five attempts in total (CI keeps three), the build's own final gate that fails because of such a job is re-run with it, and a real failure, a cancellation by a person, a fork run, publication and every other workflow are still never retried. The repository variable `AUTOMEXIA_CI_CAPACITY_RETRY=off` stops it for both.
