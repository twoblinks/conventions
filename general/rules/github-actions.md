---
paths:
  - "**/.github/workflows/**"
  - "**/.github/actions/**"
---
# GitHub Actions

- Every `actions/checkout` sets `persist-credentials: false`. Otherwise the
  token stays in `.git/config`, readable by every later step, including the
  build. A step that pushes gets its token itself, as late as possible.
- Workflows declare `permissions:`, as narrow as the job allows. A GitHub
  App token names its permissions too (`permission-<name>` inputs).
- Secrets that can change a repository live in an environment that only
  the default branch may use, not in repository or organization secrets:
  any branch's workflow can read those.
- The flake module `workflows` checks most of this with zizmor
  (`lint-workflows`); a repository's `.github/zizmor.yml` replaces the
  default configuration.
