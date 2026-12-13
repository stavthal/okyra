# okyra plugin for Claude Code

One install gives Claude Code the okyra MCP server (`okyra mcp`) and the
okyra skill. The `okyra` binary must be on PATH first: install it as the
main README says.

```
claude plugin marketplace add /path/to/okyra     # this repo, or its git URL
claude plugin install okyra@okyra
```

Mac apps need one more step: `okyra doctor --fix`, then turn on Okyra
Helper in System Settings, Privacy and Security, Accessibility.

`skills/okyra/SKILL.md` here is a copy of the repo's `skills/okyra/SKILL.md`;
the `skill` test fails when they differ.
