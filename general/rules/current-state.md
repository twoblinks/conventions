# Current state

Applies to docs, READMEs and agent rules.

- Describe what is true now and the rules that apply now. No history:
  no "previously", "we moved from", "since <date>", no options that were
  evaluated and rejected. One line of reason for the current choice is fine.
- No measured statistics (counts, sizes, rates, memory use, timings):
  they go stale with every change. Settings and limits are fine. Put
  measurements, with their date, in a proposal or decision record and
  link it.
- History, evaluations and decision records go in separate files named for
  that purpose (e.g. `docs/decisions/`, `CHANGELOG.md`). Link them; do not
  inline them. Often the commit message is enough.
- Ongoing work: note the exceptions where a reader needs them ("TODO: host
  X still uses the old setup"). When the work is done, delete the note or
  move it to a history file. Do not add "done on <date>".
