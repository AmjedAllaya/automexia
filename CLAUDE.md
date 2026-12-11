# Claude Code entry point

Claude Code reads this file instead of `AGENTS.md`, so the import below loads the repository's AI contributor contract. `AGENTS.md` stays the single authority; do not copy its rules into this file.

@AGENTS.md

Skill routes such as `$automexia-feature-planning` name folders under `.agents/skills/`, which Claude Code does not discover on its own. When a route's phase begins, read `.agents/skills/<name>/SKILL.md` and only the references it routes; do not preload the other skills.
