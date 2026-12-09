"""Envoi des annonces vers un webhook Discord : file bornée, débit limité, respect du 429.

Un seul fil d'envoi. Le reste du programme appelle `publier()`, qui ne bloque
jamais. L'adresse du webhook est un secret : elle n'est jamais journalisée.
"""

import collections
import http.client
import json
import logging
import threading
import time
import urllib.error
import urllib.request
from dataclasses import dataclass, field

from . import __version__

journal = logging.getLogger("pont.discord")

LONGUEUR_MAX_DISCORD = 2000  # limite de Discord pour le champ « content »
LONGUEUR_LOT = 1900          # plusieurs annonces en attente sont regroupées jusqu'à cette taille
ESSAIS_MAX = 4
ATTENTE_429_MAX = 600.0
ATTENTE_429_DEFAUT = 5.0


@dataclass
class Reponse:
    code: int
    entetes: dict[str, str] = field(default_factory=dict)  # noms en minuscules
    corps: bytes = b""


def _nombre(valeur, defaut: float | None = None) -> float | None:
    try:
        return float(valeur)
    except (TypeError, ValueError):
        return defaut


def attente_429(reponse: Reponse) -> float:
    """Durée demandée par Discord : en-tête Retry-After, sinon « retry_after » du corps JSON."""
    secondes = _nombre(reponse.entetes.get("retry-after"))
    if secondes is None:
        try:
            secondes = _nombre(json.loads(reponse.corps or b"{}").get("retry_after"))
        except (ValueError, AttributeError):
            secondes = None
    if secondes is None:
        secondes = ATTENTE_429_DEFAUT
    return min(max(secondes, 0.0), ATTENTE_429_MAX)


class Expediteur:
    """File d'attente bornée + fil d'envoi vers le webhook."""

    def __init__(self, url: str, intervalle: float = 1.0, taille_file: int = 50,
                 delai_http: float = 10.0, poster=None, horloge=time.monotonic,
                 attendre=None) -> None:
        self._url = url
        self.intervalle = intervalle
        self._delai_http = delai_http
        self._file: collections.deque[str] = collections.deque()
        self._taille_file = taille_file
        self._condition = threading.Condition()
        self._arret = threading.Event()
        self._fil: threading.Thread | None = None
        self._prochain_envoi = 0.0
        self.perdus = 0
        # Points d'injection pour les tests (faux réseau, fausse horloge).
        self._poster = poster or self._poster_http
        self._horloge = horloge
        self._attendre = attendre or self._arret.wait

    # --- côté appelant -------------------------------------------------

    def publier(self, ligne: str) -> None:
        """Met une annonce en file. Si la file est pleine, la plus ancienne est abandonnée."""
        with self._condition:
            if len(self._file) >= self._taille_file:
                self._file.popleft()
                self.perdus += 1
                journal.warning("File d'annonces pleine : annonce la plus ancienne abandonnée "
                                "(%d perdues depuis le démarrage)", self.perdus)
            self._file.append(ligne[:LONGUEUR_MAX_DISCORD])
            self._condition.notify()

    def demarrer(self) -> None:
        self._fil = threading.Thread(target=self._boucle, name="envoi-discord", daemon=True)
        self._fil.start()

    def arreter(self, delai: float | None = None) -> None:
        """Arrêt propre : tente d'envoyer ce qui reste, puis attend la fin du fil."""
        self._arret.set()
        with self._condition:
            self._condition.notify_all()
        if self._fil is not None:
            self._fil.join(self._delai_http + 2.0 if delai is None else delai)
            if self._fil.is_alive():
                journal.error("Le fil d'envoi Discord ne s'est pas arrêté à temps")
            self._fil = None

    # --- fil d'envoi ---------------------------------------------------

    def _boucle(self) -> None:
        while True:
            with self._condition:
                while not self._file and not self._arret.is_set():
                    self._condition.wait()
                if not self._file:
                    return  # arrêt demandé et plus rien à envoyer
            try:
                accepte = self.envoyer_lot()
            except Exception:  # noqa: BLE001 — ce fil ne doit jamais mourir
                journal.exception("Erreur inattendue pendant l'envoi vers Discord")
                accepte = False
                self._attendre(self.intervalle)
            if not accepte and self._arret.is_set():
                with self._condition:
                    if self._file:
                        journal.warning("Arrêt : %d annonce(s) non envoyée(s)", len(self._file))
                    self._file.clear()
                return

    def _prendre_lot(self) -> str | None:
        """Retire de la file autant d'annonces qu'un message Discord peut en contenir."""
        with self._condition:
            lignes: list[str] = []
            taille = 0
            while self._file and (not lignes or taille + len(self._file[0]) + 1 <= LONGUEUR_LOT):
                taille += len(self._file[0]) + 1
                lignes.append(self._file.popleft())
        return "\n".join(lignes) if lignes else None

    def envoyer_lot(self) -> bool:
        """Envoie un message Discord (une ou plusieurs annonces regroupées). Vrai si accepté."""
        contenu = self._prendre_lot()
        if contenu is None:
            return False
        for essai in range(1, ESSAIS_MAX + 1):
            # Débit : jamais plus d'une requête par `intervalle` secondes.
            reste = self._prochain_envoi - self._horloge()
            if reste > 0:
                self._attendre(reste)
            self._prochain_envoi = self._horloge() + self.intervalle
            try:
                reponse = self._poster(contenu)
            except (OSError, http.client.HTTPException) as erreur:
                journal.warning("Discord injoignable (%s), essai %d/%d",
                                self._masquer(erreur), essai, ESSAIS_MAX)
                pause = 2.0 * essai
            else:
                if 200 <= reponse.code < 300:
                    # Quota épuisé annoncé par Discord : on patiente avant le prochain envoi.
                    if reponse.entetes.get("x-ratelimit-remaining") == "0":
                        repos = _nombre(reponse.entetes.get("x-ratelimit-reset-after"), 0.0)
                        self._prochain_envoi = max(self._prochain_envoi,
                                                   self._horloge() + min(repos, ATTENTE_429_MAX))
                    return True
                if reponse.code == 429:
                    pause = attente_429(reponse)
                    journal.warning("Discord demande de ralentir (429) : pause de %.1f s", pause)
                elif reponse.code >= 500:
                    journal.warning("Erreur %d côté Discord, essai %d/%d",
                                    reponse.code, essai, ESSAIS_MAX)
                    pause = 2.0 * essai
                else:
                    journal.error("Discord a refusé l'annonce (code %d) : vérifiez "
                                  "DISCORD_WEBHOOK_URL (webhook supprimé ?)", reponse.code)
                    return False
            if self._arret.is_set():
                break  # à l'arrêt, on ne s'acharne pas
            if essai < ESSAIS_MAX:
                self._attendre(pause)
        self.perdus += 1
        journal.error("Annonce abandonnée après plusieurs échecs (%d perdues)", self.perdus)
        return False

    def _poster_http(self, contenu: str) -> Reponse:
        """POST JSON vers le webhook. Lève une exception si le réseau échoue."""
        corps = json.dumps({"content": contenu, "allowed_mentions": {"parse": []}}).encode()
        requete = urllib.request.Request(self._url, data=corps, method="POST", headers={
            "Content-Type": "application/json",
            # Discord refuse l'agent utilisateur par défaut de urllib.
            "User-Agent": f"pont-discord/{__version__}",
        })
        try:
            with urllib.request.urlopen(requete, timeout=self._delai_http) as reponse:
                return Reponse(reponse.status, {k.lower(): v for k, v in reponse.headers.items()},
                               reponse.read(4096))
        except urllib.error.HTTPError as erreur:  # réponse HTTP avec un code d'erreur
            with erreur:
                return Reponse(erreur.code, {k.lower(): v for k, v in erreur.headers.items()},
                               erreur.read(4096))

    def _masquer(self, erreur: BaseException) -> str:
        """Texte d'une erreur, garanti sans l'adresse secrète du webhook."""
        texte = f"{type(erreur).__name__} : {getattr(erreur, 'reason', erreur)}"
        jeton = self._url.rstrip("/").rsplit("/", 1)[-1]
        return texte.replace(self._url, "<webhook>").replace(jeton, "<secret>")
