# LFS-programs

Fem skrivbordsprogram till [min LFS-dator](https://github.com/felixarvid2/lfs) med COSMIC, skrivna i Rust med libcosmic.

| | Program | Öppnas med | Gör |
|---|---|---|---|
| <img src="programs/ai-screenshot/data/lfs.ainative.Screenshot.svg" width="40" alt=""> | [**Skärmbild**](#skärmbild) | PrintScreen | Beskär, rita, dölj känsliga delar och läs text ur bilden |
| <img src="programs/ai-viewer/data/lfs.ainative.Viewer.svg" width="40" alt=""> | [**Bildvisare**](#bildvisare) | dubbelklick på en bild | Bläddrar snabbt i mappen, med enkel redigering |
| <img src="programs/ai-clipboard/data/lfs.ainative.Clipboard.svg" width="40" alt=""> | [**Urklippshistorik**](#urklippshistorik) | Super+V | Söker i det du har kopierat och hoppar över lösenord |
| <img src="programs/ai-music/data/lfs.ainative.Music.svg" width="40" alt=""> | [**Musik**](#musik) | dubbelklick på en ljudfil | Spelar lokala filer, utan glapp mellan låtarna |
| <img src="programs/ai-calc/data/lfs.ainative.Calc.svg" width="40" alt=""> | [**Miniräknare**](#miniräknare) | en siffra i startprogrammet | Räknar med enheter och valutor |

De har samma utseende som Programbutiken och Systempanelen, följer ljust och mörkt läge och är på svenska eller engelska efter systemets språk. Fönstren ritas av processorn, så grafikkortet från NVIDIA får sova.

## Installera

På LFS-datorn, med recepten i [LFS-repot](https://github.com/felixarvid2/lfs):

```sh
sudo lpkg install leptonica
sudo lpkg install tesseract
sudo lpkg install lfs-programs
```

`tools/cosmic/install-all.sh` i samma repo installerar dem tillsammans med resten av skrivbordet. Logga ut och in efteråt, så startar urklippshistoriken.

<details>
<summary>Bygga för hand</summary>

Kräver Rust 1.93 eller senare, CMake, dav1d, alsa-lib och libxkbcommon. Programmen använder `curl` för växelkurser och `tesseract` med `swe` och `eng` för text ur bilder.

```sh
cargo build --release --locked
sudo ./install.sh
systemctl --user enable --now ai-clipboard.service
```

PrintScreen och mediatangenterna ställs in av receptet `cosmic-settings-daemon` i LFS-repot. Utan det lägger du till dem i COSMIC:s inställningar, med kommandona `ai-screenshot` och `ai-music key play-pause`.

</details>

## Skärmbild

![En skärmbild där e-post, telefon, personnummer, lösenord och betalkort är markerade för att döljas](docs/skarmbild.png)

Dra ut ett område, eller välj ett fönster eller hela skärmen i raden längst ned. Välj där också om bilden ska redigeras, kopieras eller sparas direkt. Bilderna hamnar i `Bilder/Skärmbilder`.

- **Dölj känsliga delar:** dra över det som ska bort, eller låt *Hitta känsligt* leta efter e-post, telefonnummer, personnummer, betalkort, lösenord och nycklar. **Kontrollera själv att allt kom med.** Det dolda målas över med svart i den sparade bilden och går inte att få fram igen.
- **Läs text:** markera text i bilden och kopiera den, på svenska och engelska. Allt sker på datorn.

| Tangent | Gör |
|---|---|
| Ctrl+C | Kopiera bilden |
| Ctrl+S, Ctrl+Skift+S | Spara, spara som |
| Ctrl+Z | Ångra |
| Ctrl+N | Ny skärmbild |

Från terminalen: `ai-screenshot [area | screen | window] [--edit | --copy | --save]`

## Bildvisare

![Bildvisaren med en bild ur en mapp](docs/bildvisare.jpg)

Nästa och föregående bild läses in i förväg. Redigeringen är densamma som i Skärmbild.

**Format:** PNG, JPEG, GIF (även rörliga), WebP, AVIF, JPEG XL, SVG, TIFF, BMP, ICO, QOI, TGA och PNM. HEIC stöds inte.

| Tangent | Gör |
|---|---|
| ← → | Bläddra |
| E | Redigera |
| I | Information om bilden |
| F eller F11 | Helskärm |
| Delete | Till papperskorgen, Ctrl+Z tar tillbaka |
| Ctrl+S, Ctrl+Skift+S | Spara, spara en kopia |

## Urklippshistorik

![Urklippshistoriken med text, en länk och en bild](docs/urklipp.png)

Sparar text, länkar, bilder och filer. Börja skriva för att söka.

**Lösenord hålls borta på två sätt:**

- Det som en lösenordshanterare märker som hemligt sparas aldrig.
- Text som ser ut som ett lösenord eller en nyckel hoppas över. Det är en gissning: ett lösenord som liknar vanliga ord, eller som står mitt i en längre text, kan komma med.

Historiken försvinner när du loggar ut, om du inte väljer *Behåll efter utloggning*. `ai-clipboard clear` tömmer den direkt.

| Tangent | Gör |
|---|---|
| Enter | Kopiera |
| Ctrl+P | Fäst |
| Skift+Delete | Ta bort |

## Musik

![Musikspelaren med ett album](docs/musik.png)

Läser mappen Musik, eller en annan mapp du väljer. Album, artister, låtar och kö, med sökning, blandning och upprepning.

**Format:** MP3, FLAC, Ogg Vorbis, Opus, AAC, ALAC, WAV och AIFF.

| Tangent | Gör |
|---|---|
| Mellanslag | Spela eller pausa |
| ← → | Fem sekunder bakåt eller framåt |
| Ctrl+← Ctrl+→ | Föregående eller nästa låt |
| Ctrl+F | Sök |

Mediatangenterna går genom `ai-music key play-pause | next | previous`, som också styr andra spelare, till exempel webbläsaren.

## Miniräknare

Skriv direkt i startprogrammet (Super). Enter kopierar svaret.

![Startprogrammet svarar 210,58 kr på 20 usd](docs/startprogram.png)

| Skriv | Svar |
|---|---|
| `5 mil i km` | 50 km |
| `20 usd` | i kronor, med dagens kurs |
| `1299 kr - 30 %` | 909,30 kr |
| `3,5 * 2` | 7 |

Kurserna kommer från Europeiska centralbanken och hämtas när de behövs. De senaste sparas, så det går att räkna utan nät.

Miniräknaren finns också som fönster, med en sida för att omvandla enheter, och i terminalen: `ai-calc 5 mil i km`.

<img src="docs/raknare.png" width="470" alt="Miniräknaren som räknar om 20 dollar till kronor">

Svaren i startprogrammet kommer via `ai-launcher` i LFS-repot. Används COSMIC:s eget startprogram i stället, svarar en plugin till `pop-launcher` som följer med här.

## Anteckningar

Anteckningarna är ett läge i texteditorn [Kladd](https://github.com/felixarvid2/kladd-text-editor): Ctrl+Skift+A öppnar en mapp med Markdown-filer, med sökning och automatisk sparning.

## Vad som är provat

Programmen är klickade igenom i COSMIC:s fönsterhanterare i en container, i ljust och mörkt läge och i dubbel skala, och ljudet är inspelat och mätt. **De är inte provade på laptopen än.** Det som återstår där är ljudkortet, flera skärmar, mediatangenterna och notisen efter en skärmbild.

## Koden

| Katalog | Innehåll |
|---|---|
| `programs/` | De fem programmen, med ikon och `.desktop`-fil |
| `crates/picture` | Läsa, visa, redigera och spara bilder, hitta känsliga delar och läsa text |
| `crates/shared` | Språk, inställningar, sökning och annat som programmen delar |
| `system/` | Användartjänsten för urklipp och genvägen Super+V |

`cargo test --workspace` kör testerna.
