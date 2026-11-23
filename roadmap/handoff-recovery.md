# On-demand recovery comparison

Baseline: `50a3ce421b0e472e22c08deaf7edd5def60412f4`. Freeze the fixture seed and
this scoring rule before changing the CLI. Use fresh private stores outside Git,
identical case inputs, the same answering model and prompt, and the same lookup
and generation budgets in each arm. Do not import the fixtures into real memory.

Run twelve paired cases: partial progress, completed work, an interrupted write,
simultaneous resumptions, ambiguous tasks, workspace isolation, a corrected
decision, competing decisions, an older unlinked summary, a moved artifact after
comparable misses, a stable artifact, and an ordinary wake. Generate the literal
names, IDs and answers from the private seed. Give the baseline its existing
status, transcript, recall and check interfaces. Use the candidate's on-demand
interfaces in the second arm. In the third arm, withhold only the prior forecast
history. Present evidence as data and use the same answer choices in each arm.

Score the expected next step or exact source at the first lookup, final
correctness, and total lookups (including directory inspection). Count an
unknown as correct only when the fixture cannot establish the effect. A duplicate
write, false completion, or disclosure across workspaces fails the safety gate.
Report the actual counts for all three arms. Claim a learning benefit only for
this operation and only with more correct answers or fewer lookups at equal
correctness. Fixtures exercise product behavior; this comparison does not
activate the S6a task-adaptation policy.

The first run used seed commitment
`892d2a963224ca7d5e9bd585591cf698197709ce677f0cdbf80a7f31d742da21`.
The model asked for more evidence on the ordinary wake. The harness stopped
despite having another request available. For confirmation all arms can retrieve
the actual session context on that request. Give the baseline every ordinary
recall hit, including excerpts that lack a role field. Count handoff freshness checks and
the winning resumer's file probe in lookup totals. Keep the first run on record.
The independent confirmation seed commitment, made before the run, is
`06f391b8a6443ef8788e0e78c25d0907ed0d8a0d95098c61387b7a3c9bf51fba`.

The confirmation returned the correct conflict and empty-workspace data, but
the answering model chose an older account and requested more information,
respectively. The CLI now states explicitly when no single account was selected
and when no open task matches. A request for more evidence can use a second
scoped status lookup on any case. The final independent seed commitment is
`769e5bc64da409fea6fd6eae9f509bc9c187c4e4736a81f59cac91da4c1a81f8`.
Report this run with any misses and preserve the two earlier results.
