# Avvio sicuro (Secure Boot)

I PC venduti con Windows hanno Secure Boot acceso: il firmware avvia solo
programmi firmati con una chiave che conosce, cioè quasi sempre una di
Microsoft. justOS parte così senza che si debba spegnere Secure Boot nel
setup del firmware: basta registrare una volta la sua chiave.

## Cosa fare la prima volta

1. Avvia il PC dalla chiavetta o dal CD di justOS (dal menu di avvio del
   firmware: F12, F8 o Esc a seconda della marca).
2. Compare un riquadro blu «**Verification failed: (0x1A) Security
   Violation**»: è normale, la chiave di justOS non è ancora registrata.
   Premi Invio su **OK**.
3. Si apre **MokManager** («Shim UEFI key management»): premi un tasto
   entro 10 secondi, poi scegli:
   1. **Enroll key from disk**
   2. il disco di justOS (di solito «JUSTOS BOOT» o «NO VOLUME LABEL»)
   3. la cartella **JUSTOS/**, poi il file **JUSTOS.CER**
   4. **Continue**, poi **Yes**
   5. **Reboot**
4. Al riavvio justOS parte. Info sistema mostra «Avvio sicuro: Attivo».

La chiave registrata vale per la chiavetta, per il CD e per justOS
installato sul disco, anche accanto a Windows: non serve rifarlo. Windows
continua a partire come prima.

Per togliere la chiave: da Linux `mokutil --delete JUSTOS.CER`. Con Secure
Boot spento justOS parte come sempre, senza chiedere nulla.

## Come funziona

```text
firmware ──(chiavi Microsoft)──▶ shim          \EFI\BOOT\BOOTX64.EFI
shim ──(chiave justOS in MOK)──▶ JustBoot      \EFI\BOOT\GRUBX64.EFI
JustBoot ──(Ed25519)──────────▶ kernel e pacchetto di avvio (slot, LIVE.SIG)
```

- **shim** e **MokManager** sono quelli di Ubuntu (shim 15.8), firmati da
  Microsoft: `scripts/get-shim.sh` li scarica a una versione fissa e ne
  controlla lo SHA-256. shim cerca `grubx64.efi` accanto a sé: è il nome
  che ha JustBoot. Senza rete la build continua senza shim (e il disco
  parte solo con Secure Boot spento, come prima).
- **JustBoot** è firmato Authenticode (RSA 2048, SHA-256) con la chiave
  `secureboot.key`; il certificato `secureboot.cer` è quello che l'utente
  registra (`JUSTOS/JUSTOS.CER` sul disco). La sezione `.sbat` dice a shim
  la generazione di sicurezza del loader (`justboot,1`): una falla grave si
  revoca alzandola.
- **Il kernel e i driver di avvio**: con Secure Boot acceso JustBoot li
  avvia solo se firmati con la chiave Ed25519 `kernel.key`, la cui parte
  pubblica è dentro JustBoot (`JUSTOS_KERNEL_KEY` alla compilazione):
  - uno slot porta la firma nell'intestazione (byte 0x80–0xC0, sui primi
    0x80 byte, che contengono lo SHA-256 di kernel e pacchetto); uno slot
    non firmato o modificato non parte, e JustBoot prova l'altro;
  - un CD o una chiavetta live hanno `JUSTOS/LIVE.SIG`, firmato, con gli
    SHA-256 di kernel, pacchetto di avvio e volume di sistema.
- Gli aggiornamenti di sistema (`make updates`) sono slot firmati con la
  stessa chiave.
- Il kernel legge la variabile `SecureBoot` e lo scrive nel registro e in
  Info sistema; `efi` nel Terminale lo mostra.

Tutto è scritto da zero in justtool (`tools/justtool/src/secureboot.rs`:
chiavi RSA, certificati X.509, firme Authenticode e PKCS#7) e in JustBoot
(`boot/uefi/src/secure.rs`, con `justtls` per Ed25519 e SHA-256).

## Chiavi

`make` crea le chiavi che mancano in `~/.justos-keys` (`SB_KEYS`), fuori
dal repository, con `justtool sb-keygen`:

| File | A cosa serve |
|---|---|
| `secureboot.key` | firma JustBoot (RSA 2048) |
| `secureboot.cer` | il suo certificato, da registrare con MokManager |
| `kernel.key` | firma slot e `LIVE.SIG` (Ed25519) |

Chi pubblica justOS le conserva come `updates.key`: un sistema installato
accetta aggiornamenti solo firmati con la stessa `kernel.key`, e la chiave
registrata dagli utenti è quella del certificato. `SECURE_BOOT=0` compila
senza firme.

Il workflow Release le prende dai secret del repository
`JUSTOS_SECUREBOOT_KEY` (il PEM di `secureboot.key`),
`JUSTOS_SECUREBOOT_CER` (`base64 -w0 secureboot.cer`) e
`JUSTOS_KERNEL_KEY` (il contenuto di `kernel.key`); senza, ogni release ha
chiavi nuove.

## Aggiornare da GitHub

Dalla 0.24 una release su GitHub porta anche `justos-<v>.slot` (kernel e
driver), `justos-<v>-files.tar.gz` (app e file di sistema) e
`justos-update.txt`, con la loro somma SHA-256 (`scripts/pack-update.sh`).
Quando la release è più nuova del sistema, il pulsante *Installa* di *Info
sistema*, o `sysupdate install` nel Terminale, li scarica, controlla le
somme e scrive lo slot nell'altra copia; i file vanno al loro posto al
primo avvio della versione nuova.

- La fiducia sta nella connessione sicura a github.com e in chi può
  pubblicare le release, non in una firma: per questo non parte mai da
  solo, a differenza degli aggiornamenti dell'indice firmato.
- Con l'avvio sicuro attivo non si usa: le chiavi di una release senza
  secret sono nuove, e JustBoot rifiuterebbe lo slot.
- `system/firmware` (138 MB) e `system/startup` non vengono toccati.
- Se la versione nuova non parte torna la precedente, ma app e file di
  sistema possono essere già quelli nuovi.

La 0.23 sa solo annunciare la 0.24. Per passarci senza chiavetta, nel
Terminale:

```
fetch https://github.com/justapps-it/justOS/releases/download/v0.24.0/justos-0.24.0.slot /home/j.slot
sysupdate install --unsigned /home/j.slot
restart
```

e, ripartito con la 0.24, le app e i file di sistema:

```
sysupdate files
restart
```

`sysupdate rollback` torna alla versione precedente.

### Da una chiavetta

Dalla 0.25, un file `.slot` di una versione più nuova nella cartella
principale di una chiavetta viene riconosciuto quando la si collega (o con
*Cerca aggiornamenti*): il pulsante *Installa* usa quello, senza scaricare
nulla. La barra lo dice, e un clic lì apre la pagina con il pulsante. Se accanto c'è `justos-<versione>-files.tar.gz` anche le app e i file
di sistema vengono da lì; altrimenti si scaricano dalla release. Valgono le
stesse regole: parte solo quando lo si chiede, e non con l'avvio sicuro.

Comandi utili:

```sh
justtool sb-keygen <cartella>
justtool sign-efi <in.efi> <out.efi> --key <pem> --cert <cer>
justtool verify-efi <file.efi> --cert <cer>
```

## Prove

`make test-secureboot` usa OVMF con Secure Boot (QEMU, macchina q35 con
SMM):

1. con le chiavi Microsoft shim rifiuta JustBoot e apre MokManager; la
   prova registra `JUSTOS.CER` dal CD con i tasti, come un utente, e dopo
   il riavvio il kernel parte con «Secure Boot: on»;
2. un CD firmato con un'altra chiave si ferma in JustBoot;
3. con le chiavi «snakeoil» di OVMF un JustBoot firmato con quelle parte
   senza shim, uno non firmato è rifiutato dal firmware.

## Limiti

- Il volume di sistema di un disco installato (`sys:`, JustFS) non è
  verificato: kernel e driver di avvio sì, ma app e file di sistema si
  potrebbero cambiare da un altro sistema avviato sulla stessa macchina.
  Serve un albero di hash (tipo dm-verity) o la cifratura del disco.
- I driver caricati dopo l'avvio dal volume di sistema non sono firmati.
- Il caricatore BIOS non ha niente di tutto questo (il BIOS non ha Secure
  Boot).
- shim è quello di Ubuntu: va bene finché Microsoft non lo revoca
  (`SbatLevel`); allora si aggiorna `scripts/get-shim.sh`. Avere uno shim
  proprio firmato da Microsoft richiede la revisione di
  [shim-review](https://github.com/rhboot/shim-review).
