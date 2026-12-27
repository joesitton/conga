<!-- stan:start -->
<!-- Managed by stan. Change stan.toml instead. -->
## Code rules

- Before you finish, run `mise run format`, `mise run lint`, `mise run typecheck` and `mise run test`.
- Fix what a tool reports. Don't silence the rule or edit a generated file. `mise run stan explain <rule>` gives the reason and examples. When a rule is wrong here, ask the user for an exception in `stan.toml`.
- Then run `mise run stan review --base <branch>`, with the branch that the work started from, and check your change against the rules it lists.
<!-- stan:end -->
