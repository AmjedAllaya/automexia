Added

- JSON, YAML, TOML and INI output is easier to scan. Quoted keys such as
  `"name":` take the label color while their values keep their own, `true`,
  `false` and `null` have their own look where a value goes, and `key = value`
  pairs get a label and a quiet `=`. Quoted words in ordinary sentences, such as
  `cat: '/etc/x': Permission denied`, are not mistaken for keys. See
  [Readable output](../docs/user-guide/readable-output.md).
