# Working on Aptus Explorer

Aptus Explorer is a simple file explorer, designed to be fast and stable.  Most of the design and code is written by Claude, so these conventions exist to keep the project coherent across many separate sessions.

## Before starting work

1. Read `README.md`, then the documents relevant to the task. At minimum, read `docs/requirements.md` and, when written, `docs/design.md`.

## Rules

- **Branches and pull requests:** each body of work goes on a meaningfully named branch (e.g. `m1-document-model`, `node-tool-join`) with its own pull request against `main`, normally linked to a GitHub issue.

- Where multiple pull-requests are generated and may conflict, stack them so that they can be reviewed and merged in order.

- **UK English** in the UI, documentation, comments and identifiers where practical (colour, centre, millimetre, licence as a noun). Every user-visible string goes through some form of internationalisation method; never hard-code UI text.

- Tests should be implemented to ensure correct operation.

- If the cloud environment restricts access to a website that would be useful for development, ask for access (and it will usually be granted).

- Don't use github actions without checking with the owner first.

- If anything is ambiguous in the requirements, ask.

- When writing code, explicit is better than implicit (e.g. use parentheses rather than depending on operator precedence) and comments should be extensive.

- **Keep the documentation current.** Any change to architecture, the file format, keyboard shortcuts or behaviour must update the matching document in `docs/` in the same commit. Significant design choices get a section in `docs/design.md` (what was chosen, the alternatives, and what follows).

- Never copy other products' code, icons, text or templates; never drive or take data from commercial software.

- UI interactions are subjective; propose options (with mocked-up screenshots) and allow the owner to review.

- Wherever practical, compilation should be via docker compose containers so that the user does not need to install any software on their machine apart from a few key basics:
    - Git
    - Mercurial
    - docker (and docker compose)
    - bash / fish shells
    - python 3

- Respect .editorconfig unless there's a good reason not to (in which case check with the owner).

- Screenshots will often be shared via the aptus-samples repository in order to keep this repository clean.  Clone that into the working directory but ensure its contents are git-ignored here.
