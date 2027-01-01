# Security

Kazorbit reads folders you point it at, starts commands you approve, can move or copy files, and can
stop processes you choose. Problems in any of those are security problems.

## Report a problem

Use **Security → Report a vulnerability** on this repository. Please do not open a public issue
for anything that could harm someone's files or run code they did not ask for.

Include the version, your operating system, and steps that reproduce it on a throwaway folder.
Never attach real secrets or private project files.

## What to expect

This is a small project maintained by one person. You will get a reply, and fixes for data loss
or code execution come before everything else.

## Scope notes

- Commands you save in a launch profile or run from the Scripts tab run with your own user's
  rights. Read them first, especially in a project you did not write.
- Fetch, pull, push and tidy (`git gc`) run only when a repository's own Git configuration holds settings known to
  run nothing, or ones Kazorbit replaces; otherwise the task names the setting and stops. Fetching
  and pulling run no hooks. Pushing runs the project's push hooks and, when the remote is a folder on
  your computer, that folder's, as it would in your terminal. A way around any of this is a
  vulnerability.
- A `kazorbit.json` that arrives with a project is untrusted input. Anything that runs from it
  without being shown to you first, or reaches outside the project folder, is a vulnerability.
- The MCP server answers only about projects shared on the Agents page, and only with the kinds of
  information left on there. It can change nothing. A request that gets past either limit, or that
  changes something, is a vulnerability. It does not restrain what an agent can read by other means,
  such as running commands or opening files itself.
- Secret hiding in logs, agent details and reports recognises common shapes only. Read what you
  share.
- Installing dependencies runs their install scripts, and a generator runs code it downloads, both
  with your own user's rights. Auditing uses the registry your project's configuration names.
- Comparing environment files reads `.env` and keeps only the variable names. A value leaving that
  comparison is a vulnerability.
- Project templates leave out environment files and common key files by name. Check a template before
  you share anything made from it.
- The secret scan is a hint, not a guarantee.
- The downloads are not signed with an Apple or Windows certificate. Get them only from this
  repository's releases and check them against `SHA256SUMS`.
- The macOS and Windows builds are experimental. Windows has no backup or cleanup yet.
- Backups carry checksums that detect damage. They are not signed, so they do not prove who
  made them.
