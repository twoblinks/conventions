# Writing

Applies to code comments, docs, commit messages, PR descriptions, agents'
status updates and chat.

- Use simple, precise, short language. Do not try to sound smart.
- Prefer plain words over jargon. Define a term once if it is needed.
- Say what happens for the reader, and show an abstract point with a
  concrete example. "Vera opens Sherry's link to one file and can read
  the whole folder", not "read access is granted per folder". In a
  proposal: the behaviour first, then the example, then the detail an
  implementer needs.
- Name the people of an example so that the name tells the role, and
  say the role once: Sherry owns the share, Vera can only view it,
  Derrick synced it to his disk. Not "Alice" and "Bob", which tell the
  reader nothing.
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
