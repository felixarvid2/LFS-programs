# LFS-programs

Fem egna skrivbordsprogram till [min LFS-dator](https://github.com/felixarvid2/lfs) med COSMIC. De är skrivna i Rust med libcosmic, precis som Programbutiken och Systempanelen, så de har samma utseende, följer ljust och mörkt läge och är på svenska eller engelska efter systemets språk. Fönstren ritas av processorn, så NVIDIA-kortet får sova.

| Program | Kommando | Vad det gör |
|---|---|---|
| **Skärmbild** | `ai-screenshot` (PrintScreen) | Tar en bild av ett område, ett fönster eller hela skärmen. Beskär, vrid, rita, dölj känsliga delar och läs text ur bilden |
| **Bildvisare** | `ai-viewer` | Bläddrar snabbt i en mapp, med samma redigering som Skärmbild |
| **Urklippshistorik** | `ai-clipboard` (Super+V) | Sök i det du har kopierat. Lösenord sparas inte |
| **Musik** | `ai-music` | Spelar musiken i dina filer, utan glapp mellan låtarna |
| **Miniräknare** | `ai-calc` | Räknar och omvandlar enheter och valutor, även direkt i COSMIC:s startprogram |

Anteckningarna är ett läge i [Kladd](https://github.com/felixarvid2/kladd-text-editor), se [Anteckningar i Kladd](#anteckningar-i-kladd).

## Skärmbild

![En skärmbild där e-post, telefon, personnummer, lösenord och betalkort är markerade för att döljas](docs/skarmbild.png)

- Dra ut ett område, eller byt till fönster eller hela skärmen i raden längst ned. Det du väljer att göra med bilden (redigera, kopiera eller spara) är förvalt nästa gång.
- **Dölj känsliga delar:** dra över det som ska bort, eller låt *Hitta känsligt* leta efter e-postadresser, telefonnummer, personnummer, betalkort, lösenord och nycklar. Kontrollera själv att allt kom med. Det dolda målas över med svart i den sparade bilden, så det går inte att få fram igen.
- **Läs text:** markera text i bilden och kopiera den. Det görs på datorn med Tesseract, på svenska och engelska.
- Bilderna sparas i `Bilder/Skärmbilder`.

```sh
ai-screenshot [area|screen|window] [--edit|--copy|--save]
```

## Bildvisare

![Bildvisaren med en bild ur en mapp](docs/bildvisare.jpg)

PNG, JPEG, GIF (även rörliga), WebP, AVIF, JPEG XL, SVG, TIFF, BMP, ICO, QOI, TGA och PNM. Nästa och föregående bild läses in i förväg. Pilarna bläddrar, F11 ger helskärm, Delete slänger i papperskorgen och Ctrl+Z tar tillbaka. HEIC stöds inte.

## Urklippshistorik

![Urklippshistoriken med text, en länk och en bild](docs/urklipp.png)

Text, länkar, bilder och filer. Skriv för att söka, Enter kopierar, Ctrl+P fäster. Två saker håller lösenord borta:

- Det som en lösenordshanterare märker som hemligt sparas aldrig.
- Kopierad text som ser ut som ett lösenord eller en nyckel hoppas över. Det är en gissning: ett lösenord som ser ut som vanliga ord kan komma med, och likaså ett som står mitt i en längre text.

Historiken ligger i minnet och försvinner när du loggar ut, om du inte väljer *Behåll efter utloggning*. `ai-clipboard clear` tömmer den.

## Musik

![Musikspelaren med ett album](docs/musik.png)

MP3, FLAC, Ogg Vorbis, Opus, AAC, ALAC, WAV och AIFF ur mappen Musik, eller en annan mapp du väljer. Album, artister, låtar och kö, sökning, blandat och upprepning. Mediatangenterna fungerar genom `ai-music key play-pause|next|previous`, som också styr andra spelare, till exempel webbläsaren.

## Miniräknare

![Miniräknaren som räknar om 20 dollar till kronor](docs/raknare.png)

Skriv som du tänker: `1299 kr - 30 %`, `5 mil i km`, `20 usd`, `3,5 * 2`. Växelkurserna kommer från Europeiska centralbanken och hämtas när de behövs. De senaste sparas, så det går att räkna utan nät.

I COSMIC:s startprogram (Super) räcker det att börja med en siffra eller `=`. Enter kopierar svaret.

## Anteckningar i Kladd

Ctrl+Skift+A öppnar en panel med Markdown-filerna i en mapp: sök, fäst, undermappar och automatisk sparning. `kladd --new-note` börjar på en ny anteckning. Ändringen ligger som en patch i [`patches/`](patches) tills den är inlagd i Kladds eget repo.

## Bygga och installera

På LFS-datorn, när recepten i [`patches/lfs.patch`](patches) är inlagda i LFS-repot:

```sh
sudo lpkg install leptonica
sudo lpkg install tesseract
sudo lpkg install lfs-programs
```

För hand krävs Rust 1.93 eller senare, CMake, dav1d, alsa-lib och libxkbcommon. När programmen körs används `curl` (växelkurser) och `tesseract` med `swe` och `eng` (text ur bilder).

```sh
cargo build --release --locked
sudo ./install.sh
systemctl --user enable --now ai-clipboard.service
```

## Koden

| Katalog | Innehåll |
|---|---|
| `crates/shared` | Språk, inställningar, sökning och annat som alla programmen använder |
| `crates/picture` | Läsa, visa, redigera och spara bilder, hitta känsliga delar och läsa text |
| `programs/` | De fem programmen, med ikon och `.desktop`-fil |
| `system/` | Användartjänsten för urklipp och genvägen Super+V |

`cargo test --workspace` kör testerna.
