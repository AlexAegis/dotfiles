# [python](https://www.python.org/)

> [Arch Wiki](https://wiki.archlinux.org/index.php/Python)\
> [Gentoo Wiki](https://wiki.gentoo.org/wiki/Python)

`python` comes from the system. [uv](https://docs.astral.sh/uv/) manages the
other versions and the programs from [PyPI](https://pypi.org/). It downloads a
missing version when a command asks for it.

| Command                           | Effect                                 |
| --------------------------------- | -------------------------------------- |
| `uvx <program>`                   | runs a program without installing it   |
| `uv tool install <program>`       | installs a program                     |
| `uv python install 3.12`          | adds `python3.12` to `PATH`            |
| `uv run --python 3.12 <script>`   | runs a script with that version        |
| `uv python pin 3.12`              | writes `.python-version` for a project |
| `uv venv --seed --python 3.12`    | creates `.venv` with `pip` in it       |
| `uv python list --only-installed` | lists the installed versions           |

The module keeps the newest version installed for `uv`, but not in `PATH`: CMake
can pick a version there in place of the system `python`. An update of the
module upgrades each version and program that `uv` installed. The previous patch
release stays until `uv python uninstall <version>`, because a virtual
environment can still use it.
