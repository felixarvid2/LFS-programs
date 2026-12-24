# Kalendern, i Rattle

[Rattle](https://github.com/anthropics/rattle) är Anthropics Rust-liknande språk för program som kan bevisas göra det de ska. Kalendern är skriven i dialekten som ligger närmast vanlig Rust (`#![dialect(Rust)]`), och ritar sitt fönster själv: den pratar Wayland direkt och använder Cairo, Pango och libxkbcommon, som redan finns i LFS-bygget.

**Värt att veta om Rattle:** det är en forskningsversion som Anthropic inte underhåller eller har säkerhetsgranskat. Det finns inga färdiga binärer, så kompilatorn byggs här från källkod, låst till en commit.

**Kalendern är inte bevisad.** Kompilatorn byggs utan bevisdelen, som behöver 32 GB minne och flera timmar till. Räkning och index kontrolleras i stället medan programmet kör. Rattle lämnar inga garantier för sådana byggen: enligt [dess dokumentation](https://github.com/anthropics/rattle/blob/main/rattle/docs/THREAT_MODEL_DETAILS.md#safe-code-can-corrupt-memory-in-an-unproved-build) kan även kod utan `unsafe` skriva fel i minnet i ovanliga fall.

## Installera

Kopiera recepten till LFS-repot och bygg:

```sh
sudo cp -r recipes/rattle recipes/ai-calendar /usr/src/ai-native-lfs/recipes/
sudo lpkg install rattle         # runt fem timmar på fyra kärnor
sudo lpkg install ai-calendar    # under en minut
sudo lpkg remove rattle          # om du vill, den behövs bara för att bygga
```

Påminnelserna börjar vid nästa inloggning. De visas av `ai-calendar-remind.timer`, som tittar varje minut, även när kalendern är stängd.

För att fråga agenten ska du vara med i gruppen `ai-users`, precis som för panelen. Kalendern säger till om något saknas.

<details>
<summary>Bygga för hand</summary>

```sh
rustup toolchain install nightly-2026-08-15 --profile minimal --target x86_64-unknown-linux-musl
git clone https://github.com/anthropics/rattle
git -C rattle checkout 3237c1496bb7566637d2bacf51c67d8c984d4e56
./toolchain.sh rattle ~/rattle-kompilator
./build.sh ~/rattle-kompilator
sudo ./install.sh
systemctl --user enable --now ai-calendar-remind.timer
```

`toolchain.sh` fortsätter ungefär där den slutade om den avbryts. Bara sista steget görs om från början.

</details>

## Vad som är provat

Kalendern är byggd med Rattles kompilator och provad i en container:

- 27 enhetstester (`./test.sh ~/rattle-kompilator`).
- Fönstret genomklickat i Sway, i ljust och mörkt läge, smalt fönster och dubbel skala. Den startar också i Weston.
- Alla kommandon i terminalen.

Agenten är provad mot en låtsad goose, inte en riktig, och påminnelserna mot ett låtsat `notify-send`. Kalendern är inte provad i COSMIC eller på laptopen.

Båda recepten är körda med `lpkg` i en testrot. Ett steg hoppades över där: när AnTT bygger kompilatorn, som tar flera timmar. Det är kört för hand med samma skript, i tre omgångar.

## Begränsningar

- Kalendern synkar inte med Google, iCloud eller andra. Mappen med `.ics`-filer följer samma upplägg som vdirsyncer använder, men det är inte provat.
- Händelser sparas i datorns lokala tid, utan tidszon. Tider i importerade filer räknas om.
- Ovanliga upprepningsregler i importerade filer behålls i filen, men kalendern visar bara det första tillfället.

## Koden

| Katalog | Innehåll |
|---|---|
| `dates/` | Datum, veckonummer, påsk och svenska helgdagar |
| `ai-calendar/src/` | Kalendern |
| `ai-calendar/src/agent.rt`, `suggest.rt` | Samtalet med goose, och vad som gör ett svar till ett förslag |
| `ai-calendar/src/wire.rt`, `window.rt` | Wayland |
| `tests.rt`, `test.sh` | Kör enhetstesterna |
| `recipes/` | lpkg-recepten för Rattle och kalendern |
