Fixed

- ### Performance

  - The weekly performance trend no longer treats timer noise as drift. The first
    scheduled run recorded the idle recovery checkpoint at 187,000x, and the two
    earlier runs on the same commit had measured 95,600x and 171,000x, because its
    fast side is a few hundred nanoseconds. Judged against 60% of its own median,
    a quiet run would have failed the week. A baseline now counts for at most 50
    times its rule's floor, so a rule far above its floor is judged against a
    line of 30 times that floor, which a fast side that became many times slower
    still crosses. Rules near their floor are judged as before. The job summary
    gains a "Drift below" column and the drift annotation names that line.
