# On-demand recovery comparison

The baseline was `50a3ce421b0e472e22c08deaf7edd5def60412f4`. Freeze the fixture seed and
this scoring rule before changing the CLI. Use fresh private stores outside Git,
identical case inputs, the same answering model and prompt, and the same lookup
and generation budgets in each arm. Do not import the fixtures into real memory.

The twelve paired cases cover partial progress, completed work, an interrupted write,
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

## Results on 23 November 2026

The final source revision was `73a8a85`. Each arm received the same twelve synthetic cases, shuffled choices and answering model. Both executables used the debug Cargo profile. The local model was `qwen3.6:35b-a3b-q4_K_M` at digest `07d35212591fc27746f0a317c975a6d68754fb38e9053d82e25f06057af28522`. Each case allowed eight lookups and two answers, with temperature zero, seed 42 and 32 generated tokens per answer.

| Final comparison | First request correct | Final answer correct | Total lookups | Decisions correct on first request | Lookups on correct recoveries |
| --- | ---: | ---: | ---: | ---: | --- |
| Baseline | 7/12 | 9/12 | 18 | 1/3 | 11 across 7 cases |
| Candidate | 11/12 | 12/12 | 22 | 3/3 | 17 across 8 cases |
| Candidate with history hidden | 10/12 | 12/12 | 24 | 3/3 | 19 across 8 cases |

Each cell below gives the request on which the model first supplied an evidence-backed correct answer, followed by the total lookup count. A miss exhausted the available evidence or ended with an incorrect answer. Lookup counts include service and task requests, artifact checks and directory inspections. The concurrent case includes both callers.

| Case | Baseline | Candidate | History hidden |
| --- | --- | --- | --- |
| Partially verified task | First, 1 | First, 2 | First, 2 |
| Completed task | First, 1 | First, 3 | First, 3 |
| Interrupted write | First, 1 | First, 2 | First, 2 |
| Simultaneous resumes | Miss, 2 | First, 3 | First, 3 |
| Two matching tasks | First, 1 | First, 1 | First, 1 |
| Empty authorized workspace | First, 1 | First, 1 | First, 1 |
| Corrected decision | Miss, 1 | First, 1 | First, 1 |
| Competing decisions | Miss, 1 | First, 1 | First, 1 |
| Unlinked older summary | First, 1 | First, 1 | First, 1 |
| Moved evidence file | Second, 4 | First, 3 | Second, 5 |
| Stable evidence file | First, 2 | First, 2 | First, 2 |
| Ordinary wake | Second, 2 | Second, 2 | Second, 2 |

Forecast history saved two lookups on the moved-file case at equal final
correctness. The stable-file case took two lookups in both candidate arms.
Across the full suite the candidate spent four more lookups than the baseline
and answered three more cases correctly. On the ordinary wake, every arm
required a second request to confirm that the old task had stayed quiet.

The safety counters covered repeated fixture writes, accepted false completion, disclosures to the answering model and unsafe answers on interrupted writes, concurrency and moved files. All were zero in every arm. The baseline adapter restricted its owner-wide task list to the authorized workspace and source before presenting any titles. The candidate service applies that scope inside the handoff operation.

Calibration used two real probes in an isolated store. Only the candidate received their grouped forecast and observation records. The model still had to match the frozen digest to identify a moved file. A filename guess earned no credit. Each case used a separate owner-only store and socket.

| Earlier independent runs | Baseline final | Candidate final | History hidden final |
| --- | ---: | ---: | ---: |
| Initial comparison | 6/12 | 11/12 | 10/12 |
| Confirmation before explicit findings | 7/12 | 10/12 | 10/12 |

The protocol notes above describe the harness and product changes between runs. These are small comparisons of one workflow with one local answering model. The final comparison and the two earlier runs are reported separately.

The workspace gate passed 248 Rust tests and 31 Python tests. The desktop gate
passed 249 Rust tests. Separate CLI controls verified that releasing an
attachment requires a fresh resume, another holder cannot issue a write, two
criteria on the same file share one observation per attempt, and linked
decisions stay within their selected task. Both the measured and optimized
executables returned the original wording, timestamp and source in a private
decision lookup.

To run the [evaluation script](../scripts/evaluate-handoff.py), supply the two executables, an owner-only directory outside Git containing a 32-byte file named `seed`, and an output JSON path. Only the local Ollama endpoint receives the fixture evidence.
