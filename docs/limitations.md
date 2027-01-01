# Known limitations

- The Windows and macOS builds are experimental and unsigned.
- Windows has no backup, restore or disk cleanup yet. Services are ended at once, without a chance to
  shut down tidily, and dev servers end if Kazorbit itself is killed. For a process Kazorbit did not
  start, the port list cannot show its folder or command line.
- On Windows, a project opened through a network path (`\\server\share`) cannot run scripts that go
  through `cmd`, which includes npm. Map the share to a drive letter first.
- Backups do not keep file ownership, extended attributes, ACLs or set-id bits. Sockets, named pipes
  and file names that are not UTF-8 stop a backup, and the message names the file.
- Restore a backup with Kazorbit. Copying its `payload/` folder by hand loses links and permissions.
- Kazorbit never deletes an unfinished backup on its own. It lists them, and deletes one only when you
  ask.
- Backup is slow for very large numbers of small files. Some network and FUSE drives cannot finish a
  backup safely, and Kazorbit says so before copying.
- Cleanup looks up to three folders deep, and only offers what it can tie to a project manifest. Read
  what it lists before deleting from quarantine: ignored files inside a build folder go with it.
- The release readiness check reads example environment files only. The Security scan reads current
  files, not Git history, and skips large and binary files. Neither proves there are no secrets.
- On Linux and macOS, if Kazorbit is killed while services run, it picks them up again on the next
  start without their earlier output, and a service that keeps printing may stop.
- Restarting a whole profile stops it first. If the new start then fails, its dev servers stay stopped.
- Kazorbit does not watch containers. If you stop a DDEV or Lando project from a terminal, it shows as
  running until you press stop.
- Auto-detect reads the usual files and short forms. Check what it found before relying on it.
- No formal accessibility testing yet.
