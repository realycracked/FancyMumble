"""Outils communs aux tests : faux webhook Discord local et vrai serveur Mumble jetable."""

import collections
import json
import os
import shutil
import socket
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer

# Les tests parlent à 127.0.0.1 : on ne doit pas passer par un éventuel proxy de la machine.
os.environ["NO_PROXY"] = os.environ["no_proxy"] = "127.0.0.1,localhost"

JETON_SECRET = "JETON-TRES-SECRET"
BINAIRE_MUMBLE = shutil.which("mumble-server") or shutil.which("murmurd")


class FauxWebhook:
    """Petit serveur HTTP local qui joue le rôle de Discord et note ce qu'il reçoit."""

    def __init__(self, reponses=()):
        self.recus: list[dict] = []          # corps JSON reçus, dans l'ordre
        self.entetes: list[dict] = []        # en-têtes des requêtes
        self.reponses = collections.deque(reponses)  # (code, {en-têtes}, corps) à servir d'abord
        faux = self

        class Gestionnaire(BaseHTTPRequestHandler):
            def do_POST(self):
                corps = self.rfile.read(int(self.headers.get("Content-Length", 0)))
                code, entetes, reponse = (faux.reponses.popleft() if faux.reponses
                                          else (204, {}, b""))
                if code < 300:  # seules les requêtes acceptées comptent comme « publiées »
                    faux.recus.append(json.loads(corps))
                faux.entetes.append({k.lower(): v for k, v in self.headers.items()})
                self.send_response(code)
                for nom, valeur in entetes.items():
                    self.send_header(nom, valeur)
                self.send_header("Content-Length", str(len(reponse)))
                self.end_headers()
                self.wfile.write(reponse)

            def log_message(self, *args):  # silence : pas de bruit dans la sortie des tests
                pass

        self._serveur = HTTPServer(("127.0.0.1", 0), Gestionnaire)
        self.url = (f"http://127.0.0.1:{self._serveur.server_address[1]}"
                    f"/api/webhooks/1234/{JETON_SECRET}")
        self._fil = threading.Thread(target=self._serveur.serve_forever, name="faux-webhook")
        self._fil.start()

    def lignes(self) -> list[str]:
        """Toutes les annonces reçues, une par ligne (les envois regroupés sont dépliés)."""
        return [ligne for recu in list(self.recus) for ligne in recu["content"].split("\n")]

    def attendre_lignes(self, nombre: int, delai: float = 15.0) -> list[str]:
        fin = time.monotonic() + delai
        while len(self.lignes()) < nombre and time.monotonic() < fin:
            time.sleep(0.05)
        return self.lignes()

    def fermer(self) -> None:
        self._serveur.shutdown()
        self._serveur.server_close()
        self._fil.join(5)


def attendre(condition, delai: float = 15.0) -> bool:
    """Attend qu'une condition devienne vraie ; renvoie son état final."""
    fin = time.monotonic() + delai
    while not condition() and time.monotonic() < fin:
        time.sleep(0.05)
    return bool(condition())


def _port_libre(prefere: int) -> int:
    for port in (prefere, 0):
        with socket.socket() as essai:
            try:
                essai.bind(("127.0.0.1", port))
                return essai.getsockname()[1]
            except OSError:
                continue
    raise RuntimeError("aucun port libre")


class ServeurMumble:
    """Un vrai mumble-server sur un port local, avec sa base dans un dossier temporaire."""

    MOT_DE_PASSE = "mdp-serveur-test"
    MOT_DE_PASSE_SUPERUSER = "mdp-superuser-test"

    def __init__(self):
        self.port = _port_libre(int(os.environ.get("PONT_TEST_PORT", "64811")))
        self.dossier = tempfile.mkdtemp(prefix="pont-discord-test-")
        # Lancé en root, mumble-server change d'utilisateur : tout doit lui rester accessible.
        os.chmod(self.dossier, 0o777)
        self._ini = os.path.join(self.dossier, "server.ini")
        with open(self._ini, "w", encoding="utf-8") as fichier:
            fichier.write(f"database={self.dossier}/server.sqlite\nport={self.port}\n"
                          f"host=127.0.0.1\nusers=10\nallowhtml=true\nbonjour=false\n"
                          f"autobanAttempts=0\nserverpassword={self.MOT_DE_PASSE}\n")
        subprocess.run([BINAIRE_MUMBLE, "-ini", self._ini, "-supw", self.MOT_DE_PASSE_SUPERUSER],
                       check=True, capture_output=True, timeout=60)
        for nom in os.listdir(self.dossier):
            os.chmod(os.path.join(self.dossier, nom), 0o666)
        self._processus = None

    def demarrer(self) -> None:
        with open(os.path.join(self.dossier, "sortie.log"), "ab") as sortie:
            self._processus = subprocess.Popen([BINAIRE_MUMBLE, "-fg", "-ini", self._ini],
                                               stdout=sortie, stderr=subprocess.STDOUT)
        fin = time.monotonic() + 20
        while time.monotonic() < fin:
            try:
                socket.create_connection(("127.0.0.1", self.port), timeout=0.5).close()
                return
            except OSError:
                time.sleep(0.2)
        self.arreter()
        raise RuntimeError("mumble-server n'a pas démarré : " + self.journal())

    def journal(self) -> str:
        with open(os.path.join(self.dossier, "sortie.log"), encoding="utf-8",
                  errors="replace") as fichier:
            return fichier.read()[-3000:]

    def arreter(self) -> None:
        if self._processus is None:
            return
        self._processus.terminate()
        try:
            self._processus.wait(10)
        except subprocess.TimeoutExpired:
            self._processus.kill()
            self._processus.wait(5)
        self._processus = None

    def nettoyer(self) -> None:
        self.arreter()
        shutil.rmtree(self.dossier, ignore_errors=True)
