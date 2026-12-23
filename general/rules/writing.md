# Writing

Applies to code comments, docs, commit messages, PR descriptions, agents'
status updates and chat.

- Use simple, precise, short language. Do not try to sound smart.
- Prefer plain words over jargon. Define a term once if it is needed.
- Say what happens, not which mechanism does it, and show it with an
  example: a named person, a file, what each sees. "Bob asks Ada's laptop
  for a file of her other share and gets it", not "a peer that may read
  may read all of the store". In a proposal, the rule first, then the
  example, then the detail an implementer needs.
- Lead with the answer or the change. Background after, only if needed.
- Do not repeat what the reader just saw (code, diff, previous message).
- Keep default agent context brief: a trigger and a link to the relevant
  skill or document. Put longer procedures in that linked reference.
- Tables and lists for structure; prose for reasoning.
- Link what you mention: give the web URL of every PR, issue, branch, commit
  or CI run you create, trigger or refer to, so the reader can open it.
  Where Markdown is rendered (PR descriptions, PR and issue comments, an
  agent's status), make it a Markdown link with a short label:
  `[#123](https://github.com/<owner>/<repo>/pull/123)`, with the label
  `<owner>/<repo>#123` for another repository. Some renderers show a bare
  URL as plain text.
- Link a file, such as a proposal, at a commit (`/blob/<full sha>/<path>`),
  not at a branch: the link still works when the branch is gone. A file
  that is only in an open pull request: at the commit you pushed, and
  update the link after a force push.
