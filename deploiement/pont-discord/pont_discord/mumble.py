"""Client Mumble minimal : canal de contrôle seulement (TLS sur TCP), pas d'audio.

Chaque message du protocole = 2 octets de type (gros-boutiste) + 4 octets de
longueur + un message protobuf. Le client n'est PAS protégé contre les accès
concurrents : un seul fil doit l'utiliser.
"""

import hashlib
import hmac
import logging
import os
import socket
import ssl
import struct
import subprocess
import tempfile
import time
from pathlib import Path

from . import __version__, protobuf

journal = logging.getLogger("pont.mumble")

# Types de messages (voir Mumble.proto). Tout le reste est ignoré sans être décodé.
VERSION, UDPTUNNEL, AUTHENTICATE, PING, REJECT, SERVERSYNC = 0, 1, 2, 3, 4, 5
CHANNELREMOVE, CHANNELSTATE, USERREMOVE, USERSTATE, TEXTMESSAGE = 6, 7, 8, 9, 11
TYPES_UTILES = frozenset({VERSION, PING, REJECT, SERVERSYNC, CHANNELREMOVE, CHANNELSTATE,
                          USERREMOVE, USERSTATE, TEXTMESSAGE})

TAILLE_MAX = 8 * 1024 * 1024 - 1  # limite du protocole Mumble pour un message
INTERVALLE_PING = 15.0            # le serveur coupe après 30 s de silence
SILENCE_MAX = 60.0                # sans rien recevoir pendant ce temps : connexion morte

# Version annoncée au serveur : 1.5.0, dans les deux formats (ancien 32 bits, nouveau 64 bits).
_VERSION_V1 = (1 << 16) | (5 << 8)
_VERSION_V2 = (1 << 48) | (5 << 32)


class ErreurProtocole(Exception):
    """Le serveur a envoyé quelque chose d'incompréhensible."""


class ErreurEmpreinte(Exception):
    """Le certificat du serveur n'est pas celui attendu."""


class Rejet(Exception):
    """Le serveur a refusé la connexion (mot de passe, pseudo déjà pris…)."""


class Decoupeur:
    """Découpe le flux TCP en messages (type, charge utile), quel que soit le morcellement."""

    def __init__(self) -> None:
        self._tampon = bytearray()

    def alimenter(self, morceau: bytes) -> list[tuple[int, bytes]]:
        self._tampon += morceau
        messages = []
        while len(self._tampon) >= 6:
            type_, longueur = struct.unpack_from(">HI", self._tampon)
            if longueur > TAILLE_MAX:
                raise ErreurProtocole(f"message de {longueur} octets : trop gros")
            if len(self._tampon) < 6 + longueur:
                break  # message incomplet : on attend la suite
            messages.append((type_, bytes(self._tampon[6:6 + longueur])))
            del self._tampon[:6 + longueur]
        return messages


def encadrer(type_: int, charge: bytes) -> bytes:
    """Ajoute l'en-tête de 6 octets devant une charge utile."""
    return struct.pack(">HI", type_, len(charge)) + charge


def normaliser_empreinte(empreinte: str) -> str:
    """« AB:CD ef » → « abcdef » (on accepte les deux-points et les espaces)."""
    return "".join(c for c in empreinte.lower() if c in "0123456789abcdef")


def assurer_certificat(dossier: Path) -> tuple[Path, Path]:
    """Renvoie (certificat, clé) du bot, en les créant au premier démarrage.

    On passe par la commande `openssl` : la bibliothèque standard de Python ne
    sait pas fabriquer de certificat, et cela évite d'embarquer le paquet
    `cryptography` (plusieurs dizaines de Mo) pour une opération faite une fois.
    """
    certificat, cle = dossier / "certificat.pem", dossier / "cle.pem"
    if certificat.is_file() and cle.is_file():
        return certificat, cle
    dossier.mkdir(parents=True, exist_ok=True)
    # Dossier temporaire privé (0700) : la clé n'est jamais lisible par d'autres.
    with tempfile.TemporaryDirectory(dir=dossier) as tmp:
        subprocess.run(
            ["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-sha256",
             "-days", "7300", "-subj", "/CN=pont-discord",
             "-keyout", f"{tmp}/cle.pem", "-out", f"{tmp}/certificat.pem"],
            check=True, capture_output=True, timeout=120)
        os.chmod(f"{tmp}/cle.pem", 0o600)
        os.replace(f"{tmp}/cle.pem", cle)
        os.replace(f"{tmp}/certificat.pem", certificat)
    journal.info("Certificat du bot créé dans %s (à conserver : c'est son identité)", dossier)
    return certificat, cle


class ClientMumble:
    """Une connexion à un serveur Mumble, vue comme un client ordinaire."""

    def __init__(self, hote: str, port: int, pseudo: str, mot_de_passe: str = "",
                 certificat: Path | None = None, cle: Path | None = None,
                 empreinte_attendue: str = "", delai: float = 10.0) -> None:
        self.hote, self.port, self.pseudo = hote, port, pseudo
        self._mot_de_passe = mot_de_passe
        self._certificat, self._cle = certificat, cle
        self._empreinte_attendue = normaliser_empreinte(empreinte_attendue)
        self._delai = delai
        self._sock: ssl.SSLSocket | None = None
        self._decoupeur = Decoupeur()
        self._dernier_ping = 0.0
        self.derniere_reception = 0.0

    def connecter(self) -> str:
        """Ouvre la connexion TLS et s'authentifie ; renvoie l'empreinte SHA-256 du serveur."""
        contexte = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
        contexte.minimum_version = ssl.TLSVersion.TLSv1_2
        # Les serveurs Mumble ont des certificats auto-signés : pas de chaîne à
        # vérifier, la confiance repose sur l'empreinte (MUMBLE_CERT_FINGERPRINT).
        contexte.check_hostname = False
        contexte.verify_mode = ssl.CERT_NONE
        if self._certificat and self._cle:
            contexte.load_cert_chain(self._certificat, self._cle)
        brut = socket.create_connection((self.hote, self.port), timeout=self._delai)
        try:
            self._sock = contexte.wrap_socket(brut, server_hostname=self.hote)
        except BaseException:
            brut.close()
            raise
        der = self._sock.getpeercert(binary_form=True) or b""
        empreinte = hashlib.sha256(der).hexdigest()
        # Vérification AVANT d'envoyer le mot de passe du serveur.
        if self._empreinte_attendue and not hmac.compare_digest(empreinte, self._empreinte_attendue):
            self.fermer()
            raise ErreurEmpreinte(f"certificat inattendu (empreinte vue : {empreinte})")
        self._decoupeur = Decoupeur()
        self._dernier_ping = self.derniere_reception = time.monotonic()
        self.envoyer(VERSION, [(1, _VERSION_V1), (5, _VERSION_V2),
                               (2, f"pont-discord {__version__}"), (3, "Linux")])
        authentification = [(1, self.pseudo), (5, True), (6, 1)]  # opus=oui, type de client=bot
        if self._mot_de_passe:
            authentification.append((2, self._mot_de_passe))
        self.envoyer(AUTHENTICATE, authentification)
        return empreinte

    def envoyer(self, type_: int, champs: list[tuple[int, int | bool | str | bytes]]) -> None:
        if self._sock is None:
            raise ConnectionError("non connecté")
        self._sock.settimeout(self._delai)
        self._sock.sendall(encadrer(type_, protobuf.encoder(champs)))

    def lire(self, attente: float = 1.0) -> list[tuple[int, protobuf.Message]]:
        """Attend au plus `attente` secondes et renvoie les messages utiles reçus, décodés."""
        if self._sock is None:
            raise ConnectionError("non connecté")
        self._sock.settimeout(attente)
        try:
            morceau = self._sock.recv(65536)
        except TimeoutError:
            return []
        if not morceau:
            raise ConnectionError("connexion fermée par le serveur")
        self.derniere_reception = time.monotonic()
        try:
            return [(type_, protobuf.decoder(charge))
                    for type_, charge in self._decoupeur.alimenter(morceau)
                    if type_ in TYPES_UTILES]
        except ValueError as erreur:
            raise ErreurProtocole(f"message illisible : {erreur}") from erreur

    def entretenir(self) -> None:
        """À appeler régulièrement : envoie un ping si besoin, détecte une connexion morte."""
        maintenant = time.monotonic()
        if maintenant - self.derniere_reception > SILENCE_MAX:
            raise TimeoutError(f"aucune donnée du serveur depuis {SILENCE_MAX:.0f} s")
        if maintenant - self._dernier_ping >= INTERVALLE_PING:
            self._dernier_ping = maintenant
            self.envoyer(PING, [(1, int(time.time() * 1000))])

    def fermer(self) -> None:
        if self._sock is None:
            return
        try:
            self._sock.close()
        except OSError as erreur:
            journal.debug("Fermeture de la connexion Mumble : %s", erreur)
        self._sock = None
