# Changes

Versions follow [Semantic Versioning](https://semver.org): a new feature raises the second
number, fixes alone raise the third.

## 0.4.0 - 2026-12-24

- Terminal: a shell inside the window with an assistant beside it. While a `docker` command is
  typed, it explains every word, shows what can follow, and warns before data is lost or this
  machine is opened. A click types the choice; Enter stays with the user. Building needs
  `libvte-2.91-gtk4-dev` now.
- `tools/install.sh` puts the program into the menu of the desktop, with an icon.
- Before the containers of a compose file are started, the window names what can take over this
  machine or is open to the network, and ports that another program has taken.
- `docs/security.md` says what is protected against what, and what is not.

Security:

- Downloading from a container could write outside of the chosen folder: a link from an earlier
  download led there. Links are now followed inside of the container, and a target that is a
  link is refused.
- A program in a container that prints without an end could fill the memory.
- Looking at a compose file no longer fetches the parts that it includes from other servers.
- The task "Get the Newest Image" takes only compose files on this machine. The address of the
  file comes from labels, and a foreign image could have named one on the internet.
- Logos in the search come only from the sites of Docker Hub and have a limited size.
- Settings files are readable only by their owner.

Fixed:

- The map said "same data in" with no name for two containers that use folders of this machine;
  now it names a folder that both see.
- A folder with a "$" in its name, chosen in the Builder, was taken for a variable by Compose.
- Files dropped while others are still being uploaded are refused instead of mixed with them.

## 0.3.0 - 2026-12-24

- Statistics reads `docker inspect`: details of a container, ports in use, memory limits and
  more advice under Worth a Look, for example a container that runs an older image.
- Containers are renamed in their row; the protection and the schedule follow the new name.
- Volumes: their files can be looked through and downloaded, several at once. The same check
  marks are in the files of a container, and text files open with a click.
- Builder: links between services with one switch, a map of them, four ready-made stacks
  (LAMP, LEMP, WordPress, PostgreSQL), random passwords in `.env`, several images in one
  Dockerfile. How links work is in `docs/links.md`.
- Networks: a map of the containers that exist.
- Schedule: clear the cache, start, stop, restart or renew a container or a project at a
  certain time, also while the window is closed.
- A shared folder with a limit that warns at 80% and 90%, and a scan for malware if ClamAV is
  installed.
- Theme: light, dark, or the one of the system.

Fixed:

- A protection is saved at the moment of the click; before, a task of the schedule that came
  right after it could still stop the container.
- After a failed Save As the next save did not notice changes by another program.
- Output that is not text, such as a file name in an old encoding, hid the whole answer.
- The Tab key in the text of the Builder did not replace the selection.

## 0.2.0 - 2026-12-24

The first version under version control.

- Sections Statistics, Images, Containers, Volumes, Networks, Builder, Settings and Help.
- Containers: protection, start, stop, restart, delete, log, files, commands inside.
- Images: search on Docker Hub with logos and tags, pull.
- Builder for compose files and Dockerfiles: a form beside the text.
- A watcher that reports failing containers while the window is open.

Fixed while the code was put in order:

- Clearing the search text during a search left the spinner turning for ever.
- Every opened "Commands in" window kept its memory until the program ended.
- Dropping a link from a web page onto Files reported "Uploaded: 0"; now it is refused.
- An unreadable answer of `docker compose ls` looked like "no projects".
