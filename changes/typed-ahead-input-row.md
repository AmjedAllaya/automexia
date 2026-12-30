Fixed

- A command typed before the prompt appeared, for example while a new shell was
  still starting, is recognized as the current input again. Its line was not marked,
  so it was not coloured as a command and input-line actions did not see it.
