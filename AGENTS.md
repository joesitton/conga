<!-- stan:start -->
<!-- Managed by stan. Change stan.toml instead. -->
## Code rules

- Before you finish, run `mise run format`, `mise run lint`, `mise run typecheck` and `mise run test`.
- Fix the code that a tool reports. Don't silence the rule, and don't edit a generated file. When a rule is wrong here, ask the user for an exception in `stan.toml`.
- `docs/style/` explains every rule, and so does `stan explain <rule>`.
- `stan review --base <branch>` lists the rules to judge a change by. Name the branch that the work started from.

No tool fully checks these rules, so keep to them yourself:

- Give a failure and a wrong call their own exit codes (`cli/exit-codes`)
- Offer results as JSON (`cli/json-output`)
- Change files only after a flag or a yes (`cli/no-surprise-writes`)
- Find every error before the first write (`cli/stop-before-writing`)
- Update the docs in the change that makes them wrong (`docs/docs-in-same-change`)
- Keep the README to what a reader needs (`docs/short-readme`)
- Give every job a time limit (`github/job-timeouts`)
- Fix a known defect instead of writing it in a comment (`shared/no-known-defect-comments`)
- Call a function directly instead of wrapping it (`shared/no-pass-through-wrappers`)
- Fail a test that can't run (`shared/no-silent-test-skips`)
- Keep a setting with the one part that uses it (`shared/setting-lives-with-owner`)
- Test what the code does, not how it is written (`shared/test-behavior`)
- Give a caller a way to stop what waits (`shared/timeouts-and-cancellation`)
- Turn free text into checked values, not keyword matches (`shared/typed-output-for-free-text`)
- Handle the errors you expect, and let the others through (`shared/visible-errors`)
<!-- stan:end -->
