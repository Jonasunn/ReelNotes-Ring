# Ring – viðbót fyrir ReelNotes (Windows)

Tekur upp frá Ring-dyrabjöllu þegar hringt er eða hreyfing greinist og vistar á tölvunni.
Notar beina streymið (Live View), svo ekki þarf Ring-áskrift. Myndin fer samt um ský Ring:
bjallan og tölvan þurfa báðar að vera nettengdar.

## Uppsetning

1. ReelNotes: *Viðbætur › Sýsla með viðbætur › Setja upp úr skrá* og velja
   `ring-<útgáfa>-windows.rnplugin`. Ekkert annað þarf að setja upp á tölvunni.
2. Opna flipann **Ring** og skrá sig inn (lykilorð og kóði frá Ring).
3. Haka við „Ræsa upptökuna þegar ég skrái mig inn í Windows“ á tölvu sem á að taka upp alltaf.

Tölvan þarf að vera vakandi og notandinn innskráður í Windows. Hafðu aðeins eina tölvu að taka
upp í einu, annars opna báðar streymið og rafhlaðan tæmist hraðar.

## Að skoða upptökur

Flipinn Ring spilar upptökurnar beint. Örvatakkar, örvarnar á myndinni eða smellur á smámynd færa á
milli, bilslá spilar og stöðvar. *Setja á tímalínu* (eða plúsinn á smámynd) bætir upptökunni aftast
á tímalínuna í Klippa. Innskráning, eldri upptökur og stillingar eru undir *Stillingar*.

## Hvernig þetta virkar

- `tab/`: flipinn inni í ReelNotes (Rust). Sýnir stöðuna og sendir skipanir.
- `tab/src/timeline.rs`: viðbótaviðmót ReelNotes á enga skipun fyrir tímalínuna, svo þetta sendir Ctrl+2 og
  svo skrána eins og hún væri dregin inn. Breytist það í ReelNotes þarf að laga þetta hér.
- `app/`: upptökuforritið (Node). Keyrir í bakgrunni, líka þegar ReelNotes er lokað, og hættir
  sjálft þegar ný útgáfa viðbótarinnar bíður eða hún er fjarlægð.
- Gögn eru í `%APPDATA%\Rynir\plugin-data\ring`: stillingar, `ring.log` og aðgangslykill Ring,
  dulkóðaður með Windows (DPAPI) svo aðeins sami Windows-notandi getur lesið hann. Hann flyst því
  ekki á milli tölva: skráðu þig inn aftur á nýrri tölvu.
- Upptökur: `Videos\Ring\<dagur>\<dagur>_<tími>_<ding|motion|manual>_<myndavél>.mp4`.

`ring-client-api` er opið safn en ekki frá Ring, og gæti hætt að virka ef Ring breytir þjónustunni.

## Smíði

Þarf Node, Rust og Visual Studio Build Tools (C++). Notaðu stutta möppu, t.d. `C:\rb`:

```powershell
mkdir C:\rb\app; cd C:\rb\app; npm install ring-client-api@15.0.1
.\build.ps1 -Work C:\rb -ReelNotes <mappa með frumkóða ReelNotes>
```

ReelNotes neitar flipaviðbót sem er smíðuð með öðrum þýðanda eða öðru `plugin-api`. Ef það
breytist í nýrri útgáfu ReelNotes þarf að smíða viðbótina aftur með frumkóða þeirrar útgáfu.

Próf: `RING_APP=<Work>\stage\app`, afrita `test\plugin.test.mjs` í stutta möppu og keyra
`node --test`; fyrir flipann `cargo test` í `<Work>\tab`.

## Leyfi

MIT, sjá `LICENSE`. `tab/vendor/parking_lot_core` er breytt eintak af safni annarra og heldur sínu leyfi (MIT eða Apache 2.0).
