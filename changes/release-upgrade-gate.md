Added

- The release train tries the settings of the previous release and of the new one
  against each other on Linux, Windows and macOS before a release, and the go/no-go
  report shows the result. It only warns until the owner sets it to block. The runner capacity retry re-runs a lost upgrade check job like the rehearsal jobs.
