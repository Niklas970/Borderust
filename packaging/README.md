# Packages

`build.sh` writes the files for the [AUR](https://aur.archlinux.org) and for [winget](https://github.com/microsoft/winget-pkgs) from a published release. The workflow "Packages" runs after every release, tries them out and sends them in. It can also be started by hand for a release.

It only sends in what it has a secret for. Set them under Settings → Secrets and variables → Actions:

| Secret | What it is |
| --- | --- |
| `AUR_SSH_KEY` | Private SSH key of an [AUR account](https://aur.archlinux.org/register). The public half belongs into the account there. The first version creates the package `borderust-bin`. |
| `WINGET_TOKEN` | Classic GitHub token with the scope `public_repo`. It opens a pull request at winget-pkgs. Microsoft reviews it and asks once for the contributor agreement. |

A new key for the AUR, without a password:

```sh
ssh-keygen -t ed25519 -N "" -C borderust-aur -f borderust-aur
```

A program from a package leaves updates and its entry in the start menu to the package manager. Versions up to 0.3.0 do not do this yet, so they should not go to the AUR.
