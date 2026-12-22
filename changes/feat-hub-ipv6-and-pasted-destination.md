Added

- The Connection Hub single-host review and the saved-connection editor now
  accept a complete IPv6 address as the host, such as `2001:db8::1`, shown as
  `[2001:db8::1]:22` when a port is set. The prepared command passes the address
  as one exact argument with the port in `-p`. Previously every colon was refused,
  so IPv6 hosts could not be entered at all. Pasting a whole destination such as
  `operator@host.example.test:2222` or `operator@[2001:db8::1]:2222` into an empty
  host field now fills the host, user and port fields together. Every part must
  still pass the same strict checks as when typed, ambiguous or invalid text is
  refused whole, typing `@` or `:` by hand is unchanged, and an incomplete IPv6
  address cannot be confirmed or saved. Tests cover typed and pasted IPv6, the
  bracketed target, the prepared command, hostile and option-like input, and the
  saved-connection round trip.
