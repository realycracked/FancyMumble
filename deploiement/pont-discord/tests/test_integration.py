"""Test d'intégration : un VRAI mumble-server, le pont, un faux Discord local, de bout en bout.

Sauté automatiquement si le binaire `mumble-server` (ou `murmurd`) n'est pas installé.
"""

import hashlib
import os
import shutil
import signal
import ssl
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path

from pont_discord import mumble
from pont_discord.discord import Expediteur
from pont_discord.pont import Pont, charger_config
from pont_discord.protobuf import entier, texte

from .utilitaires import BINAIRE_MUMBLE, JETON_SECRET, FauxWebhook, ServeurMumble, attendre

ZW = "​"


class Participant:
    """Un second client Mumble, piloté par le test (il réutilise la classe du pont)."""

    def __init__(self, port, nom, mot_de_passe=ServeurMumble.MOT_DE_PASSE, empreinte=""):
        self.client = mumble.ClientMumble("127.0.0.1", port, nom, mot_de_passe,
                                          empreinte_attendue=empreinte)
        self.session = None
        self.salons: dict[str, int] = {}
        self.recus: list[tuple[int, dict]] = []
        self.empreinte = self.client.connecter()
        try:
            self.pomper(lambda: self.session is not None)
        except BaseException:
            self.client.fermer()
            raise

    def pomper(self, condition, delai=10.0):
        """Lit ce que le serveur envoie jusqu'à ce que la condition soit vraie."""
        fin = time.monotonic() + delai
        while not condition():
            if time.monotonic() > fin:
                raise TimeoutError("le serveur n'a pas répondu comme attendu")
            for type_, message in self.client.lire(0.2):
                self.recus.append((type_, message))
                if type_ == mumble.REJECT:
                    raise mumble.Rejet(texte(message, 2))
                if type_ == mumble.SERVERSYNC:
                    self.session = entier(message, 1)
                elif type_ == mumble.CHANNELSTATE and texte(message, 3):
                    self.salons[texte(message, 3)] = entier(message, 1)
            self.client.entretenir()

    def aller(self, salon: int):
        self.client.envoyer(mumble.USERSTATE, [(1, self.session), (5, salon)])
        # On attend que le serveur confirme le déplacement avant de continuer.
        self.pomper(lambda: any(t == mumble.USERSTATE and entier(m, 1) == self.session
                                and entier(m, 5) == salon for t, m in self.recus))
        self.recus.clear()

    def dire(self, salon: int, html: str):
        self.client.envoyer(mumble.TEXTMESSAGE, [(3, salon), (5, html)])

    def partir(self):
        self.client.fermer()


@unittest.skipUnless(BINAIRE_MUMBLE, "mumble-server n'est pas installé")
@unittest.skipUnless(shutil.which("openssl"), "commande openssl absente")
class TestIntegration(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.serveur = ServeurMumble()
        cls.addClassCleanup(cls.serveur.nettoyer)
        cls.serveur.demarrer()
        # Le super-utilisateur crée un salon permanent « Salon » sous la racine.
        admin = Participant(cls.serveur.port, "SuperUser", ServeurMumble.MOT_DE_PASSE_SUPERUSER)
        admin.client.envoyer(mumble.CHANNELSTATE, [(2, 0), (3, "Salon")])
        admin.pomper(lambda: "Salon" in admin.salons)
        cls.salon = admin.salons["Salon"]
        cls.empreinte_serveur = admin.empreinte
        admin.partir()

    def setUp(self):
        self.fils_avant = set(threading.enumerate())
        self.donnees = tempfile.mkdtemp(prefix="pont-discord-data-")
        self.addCleanup(shutil.rmtree, self.donnees, ignore_errors=True)
        self.webhook = FauxWebhook()
        self.addCleanup(self.webhook.fermer)

    def lancer_pont(self, **variables):
        """Démarre le pont complet (comme en production, signaux en moins) dans un fil."""
        config = charger_config({
            "MUMBLE_HOST": "127.0.0.1", "MUMBLE_PORT": str(self.serveur.port),
            "MUMBLE_PASSWORD": ServeurMumble.MOT_DE_PASSE,
            "DISCORD_WEBHOOK_URL": self.webhook.url, "AUTORISER_WEBHOOK_HTTP": "oui",
            "DOSSIER_DONNEES": self.donnees, "FICHIER_SANTE": f"{self.donnees}/sante",
            **variables})
        arret = threading.Event()
        expediteur = Expediteur(config.webhook, intervalle=0.05)
        expediteur.demarrer()
        pont = Pont(config, expediteur, arret, delai_min=0.3, delai_max=1.0)
        fil = threading.Thread(target=pont.executer, name="pont-test")
        fil.start()

        def arreter():
            arret.set()
            fil.join(10)
            expediteur.arreter()
            self.assertFalse(fil.is_alive(), "le pont ne s'est pas arrêté")
        self.addCleanup(arreter)
        pont.arreter_pour_test = arreter
        return pont

    def participant(self, nom, **options):
        p = Participant(self.serveur.port, nom, **options)
        self.addCleanup(p.partir)
        return p

    def test_1_bout_en_bout(self):
        # Alice est déjà dans le salon AVANT l'arrivée du bot : état initial, jamais annoncé.
        alice = self.participant("Alice")
        alice.aller(self.salon)
        with self.assertLogs("pont", level="DEBUG") as journaux:
            pont = self.lancer_pont()
            self.assertTrue(pont.connecte.wait(15), "le bot ne s'est pas connecté")

            bob = self.participant("Bob")          # simple connexion (racine) : pas d'annonce
            bob.aller(self.salon)                  # ➕ rejoint un salon occupé
            bob.dire(self.salon, '<b>Salut</b> @everyone &amp; <i>les amis</i> '
                                 '<img src="data:image/png;base64,iVBORw0KGgo="/>')
            self.webhook.attendre_lignes(2)
            bob.aller(0)                           # retour à la racine : Alice reste, rien
            alice.partir()                         # 👋 le salon se vide
            self.webhook.attendre_lignes(3)
            bob.aller(self.salon)                  # 🎧 salon vide → appel lancé
            self.webhook.attendre_lignes(4)
            bob.partir()                           # 👋 déconnexion du dernier
            lignes = self.webhook.attendre_lignes(5)
            time.sleep(0.5)                        # rien d'autre ne doit arriver ensuite
            pont.arreter_pour_test()

        self.assertEqual(self.webhook.lignes(), [
            "➕ Bob a rejoint Salon (2 personnes)",
            f"💬 Bob (Salon) : Salut @{ZW}everyone & les amis [image]",
            "👋 L'appel dans Salon est terminé",
            "🎧 Bob a lancé un appel dans Salon",
            "👋 L'appel dans Salon est terminé",
        ], lignes)
        for recu in self.webhook.recus:
            self.assertEqual(recu["allowed_mentions"], {"parse": []})
            self.assertNotIn("@everyone", recu["content"])
        sortie = "\n".join(journaux.output)
        self.assertNotIn(JETON_SECRET, sortie)                     # secret du webhook
        self.assertNotIn(ServeurMumble.MOT_DE_PASSE, sortie)       # mot de passe du serveur
        self.assertIn(self.empreinte_serveur, sortie)              # empreinte à recopier
        # Certificat persistant créé, fichier de santé tenu à jour, aucun fil oublié.
        self.assertTrue(Path(self.donnees, "certificat.pem").is_file())
        self.assertTrue(Path(self.donnees, "sante").is_file())
        self.webhook.fermer()
        self.assertEqual(set(threading.enumerate()) - self.fils_avant, set())

    def test_2_options_racine_annoncee_et_messages_coupes(self):
        pont = self.lancer_pont(IGNORER_SALON_RACINE="non", ANNONCER_MESSAGES="non")
        self.assertTrue(pont.connecte.wait(15))
        carla = self.participant("Carla")
        self.webhook.attendre_lignes(1)
        carla.dire(0, "message non relayé")
        carla.aller(self.salon)
        self.webhook.attendre_lignes(3)
        carla.partir()
        self.assertEqual(self.webhook.attendre_lignes(4), [
            "🎧 Carla a lancé un appel dans Root",
            "👋 L'appel dans Root est terminé",
            "🎧 Carla a lancé un appel dans Salon",
            "👋 L'appel dans Salon est terminé",
        ])

    def test_3_empreinte_du_certificat(self):
        # L'empreinte annoncée est bien le SHA-256 du certificat présenté par le serveur.
        pem = ssl.get_server_certificate(("127.0.0.1", self.serveur.port))
        self.assertEqual(hashlib.sha256(ssl.PEM_cert_to_DER_cert(pem)).hexdigest(),
                         self.empreinte_serveur)
        # Bonne empreinte (avec des deux-points et des majuscules) : connexion acceptée.
        jolie = ":".join(self.empreinte_serveur[i:i + 2].upper() for i in range(0, 64, 2))
        self.assertIsNotNone(self.participant("Dora", empreinte=jolie).session)
        # Mauvaise empreinte : refus avant toute authentification.
        with self.assertRaises(mumble.ErreurEmpreinte):
            Participant(self.serveur.port, "Eve", empreinte="00" * 32)
        # Et le pont, lui, ne plante pas : il journalise et réessaie.
        with self.assertLogs("pont", level="ERROR") as journaux:
            pont = self.lancer_pont(MUMBLE_CERT_FINGERPRINT="00" * 32)
            self.assertFalse(pont.connecte.wait(1.5))
        self.assertIn("MUMBLE_CERT_FINGERPRINT", "\n".join(journaux.output))

    def test_4_mauvais_mot_de_passe(self):
        with self.assertRaises(mumble.Rejet):
            Participant(self.serveur.port, "Fred", mot_de_passe="faux")
        with self.assertLogs("pont", level="ERROR") as journaux:
            pont = self.lancer_pont(MUMBLE_PASSWORD="faux")
            self.assertFalse(pont.connecte.wait(1.5))
        self.assertIn("refuse la connexion", "\n".join(journaux.output))
        self.assertEqual(self.webhook.lignes(), [])

    def test_5_reconnexion_apres_redemarrage_du_serveur(self):
        pont = self.lancer_pont()
        self.assertTrue(pont.connecte.wait(15))
        certificat = Path(self.donnees, "certificat.pem").read_bytes()
        with self.assertLogs("pont", level="WARNING"):
            self.serveur.arreter()
            self.assertTrue(attendre(lambda: not pont.connecte.is_set()), "coupure non détectée")
            time.sleep(1.0)  # quelques tentatives échouent pendant que le serveur est éteint
            self.serveur.demarrer()
            self.assertTrue(pont.connecte.wait(30), "le bot ne s'est pas reconnecté")
        # Même identité après reconnexion, et les annonces reprennent.
        self.assertEqual(Path(self.donnees, "certificat.pem").read_bytes(), certificat)
        gina = self.participant("Gina")
        gina.aller(gina.salons["Salon"])
        self.assertEqual(self.webhook.attendre_lignes(1), ["🎧 Gina a lancé un appel dans Salon"])

    def test_6_vrai_processus_et_arret_sur_sigterm(self):
        """Le service lancé comme en production (`python -m pont_discord`), arrêté par SIGTERM."""
        racine = Path(__file__).resolve().parent.parent
        env = os.environ | {
            "PYTHONPATH": str(racine), "MUMBLE_HOST": "127.0.0.1",
            "MUMBLE_PORT": str(self.serveur.port), "MUMBLE_PASSWORD": ServeurMumble.MOT_DE_PASSE,
            "MUMBLE_CERT_FINGERPRINT": self.empreinte_serveur,
            "DISCORD_WEBHOOK_URL": self.webhook.url, "AUTORISER_WEBHOOK_HTTP": "oui",
            "DOSSIER_DONNEES": self.donnees, "FICHIER_SANTE": f"{self.donnees}/sante"}
        processus = subprocess.Popen([sys.executable, "-m", "pont_discord"], env=env,
                                     stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        self.addCleanup(processus.kill)
        self.assertTrue(attendre(lambda: Path(self.donnees, "sante").is_file()), "pas de signe de vie")
        hugo = self.participant("Hugo")

        def bot_installe():
            # Le bot est prêt quand le serveur le montre « sourd » (ce qu'il demande une fois synchronisé).
            bots = {entier(m, 1) for t, m in hugo.recus
                    if t == mumble.USERSTATE and texte(m, 3) == "Annonces"}
            return any(t == mumble.USERSTATE and entier(m, 1) in bots and entier(m, 10) == 1
                       for t, m in hugo.recus)
        hugo.pomper(bot_installe, 15)
        hugo.aller(self.salon)
        self.assertEqual(self.webhook.attendre_lignes(1), ["🎧 Hugo a lancé un appel dans Salon"])
        debut = time.monotonic()
        processus.send_signal(signal.SIGTERM)
        sortie, _ = processus.communicate(timeout=10)
        self.assertEqual(processus.returncode, 0, sortie)
        self.assertLess(time.monotonic() - debut, 5.0)
        self.assertIn("Arrêt propre", sortie)
        self.assertNotIn("Traceback", sortie)
        self.assertNotIn(JETON_SECRET, sortie)
        self.assertNotIn(ServeurMumble.MOT_DE_PASSE, sortie)

    def test_7_configuration_invalide(self):
        racine = Path(__file__).resolve().parent.parent
        resultat = subprocess.run([sys.executable, "-m", "pont_discord"], capture_output=True,
                                  text=True, timeout=20, env={"PYTHONPATH": str(racine),
                                                              "PATH": os.environ.get("PATH", "")})
        self.assertEqual(resultat.returncode, 2)
        self.assertIn("MUMBLE_HOST est obligatoire", resultat.stderr)

    def test_8_robot_installe_dans_le_salon(self):
        """MUMBLE_SALON : le robot entre dans le salon, n'y est jamais compté et en voit les messages."""
        pont = self.lancer_pont(MUMBLE_SALON="salon", ECOUTER_SALONS="non")
        self.assertTrue(pont.connecte.wait(15))
        ivan = self.participant("Ivan")
        ivan.pomper(lambda: any(t == mumble.USERSTATE and entier(m, 1) == pont.annonceur.session_bot
                                and entier(m, 5) == self.salon for t, m in ivan.recus))
        ivan.aller(self.salon)
        ivan.dire(self.salon, "le robot est là")
        self.webhook.attendre_lignes(2)
        ivan.partir()
        self.assertEqual(self.webhook.attendre_lignes(3), [
            "🎧 Ivan a lancé un appel dans Salon",
            "💬 Ivan (Salon) : le robot est là",
            "👋 L'appel dans Salon est terminé",
        ])

    def test_9_sans_ecoute_les_messages_des_autres_salons_sont_invisibles(self):
        """Comportement normal de Mumble, documenté dans le README : d'où ECOUTER_SALONS."""
        pont = self.lancer_pont(ECOUTER_SALONS="non")
        self.assertTrue(pont.connecte.wait(15))
        julie = self.participant("Julie")
        julie.aller(self.salon)
        julie.dire(self.salon, "personne ne m'entend")
        julie.aller(0)
        julie.dire(0, "ici, oui")
        self.assertEqual(self.webhook.attendre_lignes(3), [
            "🎧 Julie a lancé un appel dans Salon",
            "👋 L'appel dans Salon est terminé",
            "💬 Julie (Root) : ici, oui",
        ])


if __name__ == "__main__":
    unittest.main()
