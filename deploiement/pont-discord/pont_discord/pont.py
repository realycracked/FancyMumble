"""Le pont lui-même : configuration, boucle de connexion à Mumble, arrêt propre."""

import logging
import os
import signal
import subprocess
import threading
import time
from collections.abc import Mapping
from dataclasses import dataclass, field
from pathlib import Path
from urllib.parse import urlsplit

from . import __version__, mumble
from .annonces import Annonceur
from .discord import Expediteur
from .protobuf import entier, texte

journal = logging.getLogger("pont")

DUREE_STABLE = 60.0  # une connexion qui a tenu ce temps remet le délai de reconnexion à zéro
_OUI = {"oui", "o", "1", "true", "vrai", "yes", "y", "on"}
_NON = {"non", "n", "0", "false", "faux", "no", "off"}


class ErreurConfig(Exception):
    """Variable d'environnement manquante ou invalide."""


@dataclass
class Config:
    hote: str
    webhook: str = field(repr=False)        # secret : jamais affiché
    port: int = 64738
    pseudo: str = "Annonces"
    mot_de_passe: str = field(default="", repr=False)
    empreinte: str = ""
    ignorer_racine: bool = True
    annoncer_messages: bool = True
    ecouter_salons: bool = True
    salon: str = ""
    dossier_donnees: Path = Path("/data")
    fichier_sante: Path = Path("/tmp/pont-discord.sante")


def _oui_non(env: Mapping[str, str], nom: str, defaut: bool) -> bool:
    valeur = env.get(nom, "").strip().lower()
    if not valeur:
        return defaut
    if valeur in _OUI or valeur in _NON:
        return valeur in _OUI
    raise ErreurConfig(f"{nom} doit valoir « oui » ou « non »")


def charger_config(env: Mapping[str, str]) -> Config:
    """Lit la configuration dans les variables d'environnement (sans jamais citer un secret)."""
    hote = env.get("MUMBLE_HOST", "").strip()
    if not hote:
        raise ErreurConfig("MUMBLE_HOST est obligatoire (adresse du serveur Mumble)")
    webhook = env.get("DISCORD_WEBHOOK_URL", "").strip()
    adresse = urlsplit(webhook)
    schemas = {"https", "http"} if _oui_non(env, "AUTORISER_WEBHOOK_HTTP", False) else {"https"}
    if adresse.scheme not in schemas or not adresse.netloc:
        raise ErreurConfig("DISCORD_WEBHOOK_URL est obligatoire et doit commencer par https://")
    try:
        port = int(env.get("MUMBLE_PORT", "").strip() or 64738)
    except ValueError:
        raise ErreurConfig("MUMBLE_PORT doit être un nombre") from None
    if not 0 < port < 65536:
        raise ErreurConfig("MUMBLE_PORT doit être compris entre 1 et 65535")
    empreinte = mumble.normaliser_empreinte(env.get("MUMBLE_CERT_FINGERPRINT", ""))
    if env.get("MUMBLE_CERT_FINGERPRINT", "").strip() and len(empreinte) != 64:
        raise ErreurConfig("MUMBLE_CERT_FINGERPRINT doit être une empreinte SHA-256 "
                           "(64 caractères hexadécimaux)")
    return Config(
        hote=hote, webhook=webhook, port=port,
        pseudo=env.get("MUMBLE_USERNAME", "").strip() or "Annonces",
        mot_de_passe=env.get("MUMBLE_PASSWORD", ""),
        empreinte=empreinte,
        ignorer_racine=_oui_non(env, "IGNORER_SALON_RACINE", True),
        annoncer_messages=_oui_non(env, "ANNONCER_MESSAGES", True),
        ecouter_salons=_oui_non(env, "ECOUTER_SALONS", True),
        salon=env.get("MUMBLE_SALON", "").strip(),
        dossier_donnees=Path(env.get("DOSSIER_DONNEES", "").strip() or "/data"),
        fichier_sante=Path(env.get("FICHIER_SANTE", "").strip() or "/tmp/pont-discord.sante"),
    )


class Pont:
    """Reste connecté à Mumble et transmet les annonces à l'expéditeur Discord."""

    def __init__(self, config: Config, expediteur: Expediteur, arret: threading.Event,
                 delai_min: float = 2.0, delai_max: float = 120.0) -> None:
        self.config = config
        self.annonceur = Annonceur(config.ignorer_racine, config.annoncer_messages)
        self.connecte = threading.Event()  # levé quand le bot est connecté et synchronisé
        self._expediteur = expediteur
        self._arret = arret
        self._delai_min, self._delai_max = delai_min, delai_max
        self._identite: tuple[Path, Path] | None = None
        self._empreinte_vue = ""
        self._ecoutes: set[int] = set()
        self._dernier_battement = 0.0

    def executer(self) -> None:
        """Boucle principale : se (re)connecte indéfiniment, jusqu'à la demande d'arrêt."""
        delai = self._delai_min
        while not self._arret.is_set():
            debut = time.monotonic()
            try:
                self._session()
            except mumble.ErreurEmpreinte as erreur:
                journal.error("Connexion refusée par sécurité : %s. Si le serveur a "
                              "changé de certificat, mettez à jour MUMBLE_CERT_FINGERPRINT.", erreur)
            except mumble.Rejet as erreur:
                journal.error("Le serveur Mumble refuse la connexion : %s", erreur)
            except (OSError, ValueError, mumble.ErreurProtocole) as erreur:
                journal.warning("Connexion Mumble impossible ou perdue (%s : %s)",
                                type(erreur).__name__, erreur)
            except Exception:  # noqa: BLE001 — le service ne doit jamais planter
                journal.exception("Erreur inattendue dans la session Mumble")
            if self._arret.is_set():
                break
            if time.monotonic() - debut >= DUREE_STABLE:
                delai = self._delai_min
            journal.info("Nouvelle tentative de connexion dans %.0f s", delai)
            self._patienter(delai)
            delai = min(delai * 2, self._delai_max)  # délai croissant, plafonné

    def _session(self) -> None:
        """Une connexion au serveur : ne se termine que par une exception ou la demande d'arrêt."""
        config = self.config
        certificat, cle = self._identite_bot()
        client = mumble.ClientMumble(config.hote, config.port, config.pseudo, config.mot_de_passe,
                                     certificat, cle, config.empreinte)
        try:
            empreinte = client.connecter()
            if not config.empreinte and empreinte != self._empreinte_vue:
                self._empreinte_vue = empreinte
                journal.info("Empreinte SHA-256 du certificat du serveur : %s — recopiez-la dans "
                             "MUMBLE_CERT_FINGERPRINT pour refuser tout autre certificat.", empreinte)
            self.annonceur.reinitialiser()
            self._ecoutes.clear()
            while not self._arret.is_set():
                self._battement()
                for type_, message in client.lire(1.0):
                    if type_ == mumble.REJECT:
                        raise mumble.Rejet(texte(message, 2) or f"motif n° {entier(message, 1)}")
                    for annonce in self.annonceur.traiter(type_, message):
                        self._expediteur.publier(annonce)
                    if type_ == mumble.SERVERSYNC:
                        self._apres_synchro(client)
                    elif type_ == mumble.CHANNELSTATE and self.annonceur.synchronise:
                        self._ecouter(client)
                    elif (type_ == mumble.USERREMOVE
                          and entier(message, 1) == self.annonceur.session_bot):
                        raise ConnectionError("le bot a été expulsé du serveur")
                client.entretenir()
        finally:
            self.connecte.clear()
            client.fermer()

    def _apres_synchro(self, client: mumble.ClientMumble) -> None:
        """Le serveur a fini d'envoyer l'état initial : le bot s'installe."""
        session = self.annonceur.session_bot
        # Micro coupé et « sourd » : le serveur ne nous envoie alors aucun son.
        client.envoyer(mumble.USERSTATE, [(1, session), (9, True), (10, True)])
        if self.config.salon:
            cible = [numero for numero, nom in self.annonceur.salons.items()
                     if nom.casefold() == self.config.salon.casefold()]
            if cible:
                client.envoyer(mumble.USERSTATE, [(1, session), (5, cible[0])])
            else:
                journal.warning("MUMBLE_SALON : salon « %s » introuvable, le bot reste où il est",
                                self.config.salon)
        self._ecouter(client)
        journal.info("Connecté à Mumble (%d salon(s), %d personne(s) déjà là, non annoncées)",
                     len(self.annonceur.salons), max(0, len(self.annonceur.utilisateurs) - 1))
        self.connecte.set()

    def _ecouter(self, client: mumble.ClientMumble) -> None:
        """Se met « à l'écoute » des salons pas encore écoutés, pour en recevoir les messages texte."""
        if not (self.config.ecouter_salons and self.config.annoncer_messages):
            return
        for numero in sorted(set(self.annonceur.salons) - self._ecoutes):
            client.envoyer(mumble.USERSTATE, [(1, self.annonceur.session_bot), (21, numero)])
            self._ecoutes.add(numero)

    def _identite_bot(self) -> tuple[Path | None, Path | None]:
        """Certificat client persistant ; à défaut (dossier non inscriptible…), connexion sans."""
        if self._identite is None:
            try:
                self._identite = mumble.assurer_certificat(self.config.dossier_donnees)
            except (OSError, subprocess.SubprocessError) as erreur:
                journal.error("Impossible de créer le certificat du bot dans %s (%s) : connexion "
                              "sans certificat, le serveur ne pourra pas enregistrer le bot.",
                              self.config.dossier_donnees, type(erreur).__name__)
                return None, None
        return self._identite

    def _battement(self) -> None:
        """Signe de vie pour le HEALTHCHECK : un fichier touché toutes les 10 s environ."""
        maintenant = time.monotonic()
        if maintenant - self._dernier_battement < 10.0:
            return
        self._dernier_battement = maintenant
        try:
            self.config.fichier_sante.touch()
        except OSError as erreur:
            journal.debug("Fichier de santé non mis à jour : %s", erreur)

    def _patienter(self, duree: float) -> None:
        """Attente interruptible par l'arrêt, en continuant de donner signe de vie."""
        fin = time.monotonic() + duree
        while not self._arret.is_set() and (reste := fin - time.monotonic()) > 0:
            self._battement()
            self._arret.wait(min(reste, 5.0))


def principal() -> int:
    """Lance le service ; renvoie le code de sortie du processus."""
    niveau = logging.getLevelNamesMapping().get(
        os.environ.get("NIVEAU_JOURNAL", "").strip().upper(), logging.INFO)
    logging.basicConfig(level=niveau,
                        format="%(asctime)s %(levelname)s %(name)s : %(message)s")
    try:
        config = charger_config(os.environ)
    except ErreurConfig as erreur:
        journal.error("Configuration invalide : %s", erreur)
        return 2
    arret = threading.Event()
    for signal_arret in (signal.SIGTERM, signal.SIGINT):
        signal.signal(signal_arret, lambda *_: arret.set())
    journal.info("pont-discord %s : Mumble %s:%d, pseudo « %s »",
                 __version__, config.hote, config.port, config.pseudo)
    expediteur = Expediteur(config.webhook)
    expediteur.demarrer()
    try:
        Pont(config, expediteur, arret).executer()
    finally:
        expediteur.arreter()
    journal.info("Arrêt propre.")
    return 0
