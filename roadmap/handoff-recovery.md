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
