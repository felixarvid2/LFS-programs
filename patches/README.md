# Ändringar i de andra repona

| Patch | Repo | Gör |
|---|---|---|
| `lfs.patch` | [lfs](https://github.com/felixarvid2/lfs) | Recepten `lfs-programs`, `leptonica` och `tesseract`, PrintScreen och mediatangenter, `install-all.sh` och dokumentation |
| `kladd.patch` | [kladd-text-editor](https://github.com/felixarvid2/kladd-text-editor) | Anteckningsläget |

Lägg in dem med `git am` i respektive repo:

```sh
git am ../LFS-programs/patches/lfs.patch
```

Ta bort katalogen när båda är inlagda.
