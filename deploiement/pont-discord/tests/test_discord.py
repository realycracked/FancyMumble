"""Envoi vers Discord : débit, file bornée, regroupement, 429, pannes, secret du webhook."""

import threading
import time
import unittest
import urllib.error

from pont_discord.discord import ESSAIS_MAX, Expediteur, Reponse, attente_429

from .utilitaires import JETON_SECRET, FauxWebhook

URL = f"https://discord.invalid/api/webhooks/1234/{JETON_SECRET}"


class FausseHorloge:
    """Temps simulé : « attendre » avance l'horloge au lieu de dormir."""

    def __init__(self):
        self.maintenant = 1000.0
        self.attentes: list[float] = []

    def __call__(self):
        return self.maintenant

    def attendre(self, duree):
        self.attentes.append(round(duree, 3))
        self.maintenant += duree
        return False


class FauxReseau:
    """Remplace la requête HTTP : sert des réponses préparées et note les envois."""

    def __init__(self, horloge, *reponses):
        self.horloge = horloge
        self.reponses = list(reponses)
        self.envois: list[tuple[float, str]] = []  # (instant, contenu)

    def __call__(self, contenu):
        self.envois.append((self.horloge(), contenu))
        reponse = self.reponses.pop(0) if self.reponses else Reponse(204)
        if isinstance(reponse, BaseException):
            raise reponse
        return reponse


class TestExpediteur(unittest.TestCase):
    def creer(self, *reponses, **options):
        self.horloge = FausseHorloge()
        self.reseau = FauxReseau(self.horloge, *reponses)
        return Expediteur(URL, poster=self.reseau, horloge=self.horloge,
                          attendre=self.horloge.attendre, **options)

    def test_au_plus_un_message_par_seconde(self):
        e = self.creer()
        for i in range(4):
            e.publier(f"annonce {i}")
            self.assertTrue(e.envoyer_lot())
        instants = [instant for instant, _ in self.reseau.envois]
        self.assertEqual(instants, [1000.0, 1001.0, 1002.0, 1003.0])
        self.assertEqual(self.horloge.attentes, [1.0, 1.0, 1.0])

    def test_pas_d_attente_inutile_apres_une_pause(self):
        e = self.creer()
        e.publier("a")
        e.envoyer_lot()
        self.horloge.maintenant += 30
        e.publier("b")
        e.envoyer_lot()
        self.assertEqual(self.horloge.attentes, [])

    def test_annonces_en_attente_regroupees(self):
        e = self.creer()
        for ligne in ("un", "deux", "trois"):
            e.publier(ligne)
        self.assertTrue(e.envoyer_lot())
        self.assertFalse(e.envoyer_lot())  # plus rien à envoyer
        self.assertEqual([contenu for _, contenu in self.reseau.envois], ["un\ndeux\ntrois"])

    def test_regroupement_limite_par_la_taille(self):
        e = self.creer()
        for lettre in "abc":
            e.publier(lettre * 1000)
        e.publier("x" * 5000)  # une annonce démesurée est coupée à la limite de Discord
        while e.envoyer_lot():
            pass
        tailles = [len(contenu) for _, contenu in self.reseau.envois]
        self.assertEqual(tailles, [1000, 1000, 1000, 2000])
        self.assertTrue(all(taille <= 2000 for taille in tailles))

    def test_file_bornee(self):
        e = self.creer(taille_file=3)
        with self.assertLogs("pont.discord", level="WARNING"):
            for i in range(5):
                e.publier(f"n{i}")
        self.assertEqual(e.perdus, 2)
        e.envoyer_lot()
        self.assertEqual(self.reseau.envois[0][1], "n2\nn3\nn4")  # les plus anciennes sont parties

    def test_429_avec_entete_retry_after(self):
        e = self.creer(Reponse(429, {"retry-after": "2.5"}, b'{"retry_after": 9}'))
        e.publier("important")
        with self.assertLogs("pont.discord", level="WARNING"):
            self.assertTrue(e.envoyer_lot())
        self.assertEqual(self.horloge.attentes, [2.5])
        self.assertEqual([c for _, c in self.reseau.envois], ["important", "important"])
        self.assertEqual(e.perdus, 0)

    def test_429_avec_corps_json_seulement(self):
        e = self.creer(Reponse(429, {}, b'{"message": "rate limited", "retry_after": 1.25}'))
        e.publier("x")
        with self.assertLogs("pont.discord", level="WARNING"):
            self.assertTrue(e.envoyer_lot())
        self.assertEqual(self.horloge.attentes, [1.25])

    def test_429_delais_bizarres(self):
        self.assertEqual(attente_429(Reponse(429, {"retry-after": "3"})), 3.0)
        self.assertEqual(attente_429(Reponse(429, {}, b"pas du json")), 5.0)       # défaut
        self.assertEqual(attente_429(Reponse(429, {}, b"[1, 2]")), 5.0)
        self.assertEqual(attente_429(Reponse(429, {"retry-after": "99999"})), 600.0)  # plafond
        self.assertEqual(attente_429(Reponse(429, {"retry-after": "-4"})), 0.0)

    def test_429_a_repetition_puis_abandon(self):
        e = self.creer(*[Reponse(429, {"retry-after": "2"})] * ESSAIS_MAX)
        e.publier("perdu")
        with self.assertLogs("pont.discord", level="WARNING"):
            self.assertFalse(e.envoyer_lot())
        self.assertEqual(len(self.reseau.envois), ESSAIS_MAX)
        self.assertEqual(e.perdus, 1)
        # Chaque nouvel essai a bien attendu le délai demandé.
        instants = [instant for instant, _ in self.reseau.envois]
        self.assertTrue(all(b - a >= 2.0 for a, b in zip(instants, instants[1:])))

    def test_quota_epuise_annonce_par_discord(self):
        e = self.creer(Reponse(204, {"x-ratelimit-remaining": "0",
                                     "x-ratelimit-reset-after": "4.0"}))
        e.publier("a")
        e.envoyer_lot()
        e.publier("b")
        e.envoyer_lot()
        self.assertEqual(self.reseau.envois[1][0] - self.reseau.envois[0][0], 4.0)

    def test_panne_reseau_puis_succes(self):
        e = self.creer(urllib.error.URLError("réseau coupé"), Reponse(503), Reponse(204))
        e.publier("x")
        with self.assertLogs("pont.discord", level="WARNING"):
            self.assertTrue(e.envoyer_lot())
        self.assertEqual(len(self.reseau.envois), 3)
        self.assertEqual(self.horloge.attentes, [2.0, 4.0])

    def test_refus_definitif_sans_nouvel_essai(self):
        e = self.creer(Reponse(404, {}, b'{"message": "Unknown Webhook"}'))
        e.publier("x")
        with self.assertLogs("pont.discord", level="ERROR"):
            self.assertFalse(e.envoyer_lot())
        self.assertEqual(len(self.reseau.envois), 1)

    def test_secret_jamais_journalise(self):
        e = self.creer(urllib.error.URLError(f"échec vers {URL}"),
                       OSError(f"jeton {JETON_SECRET} refusé"),
                       Reponse(500), Reponse(429, {"retry-after": "1"}))
        e.publier("x")
        with self.assertLogs("pont", level="DEBUG") as journaux:
            self.assertFalse(e.envoyer_lot())
        sortie = "\n".join(journaux.output)
        self.assertIn("injoignable", sortie)
        self.assertNotIn(JETON_SECRET, sortie)
        self.assertNotIn("webhooks/1234", sortie)


class TestExpediteurReel(unittest.TestCase):
    """Avec le vrai fil d'envoi et de vraies requêtes HTTP, vers un faux Discord local."""

    def setUp(self):
        self.fils_avant = set(threading.enumerate())

    def lancer(self, *reponses, **options):
        self.webhook = FauxWebhook(reponses)
        self.addCleanup(self.webhook.fermer)
        expediteur = Expediteur(self.webhook.url, **options)
        expediteur.demarrer()
        self.addCleanup(expediteur.arreter)
        return expediteur

    def test_format_de_la_requete(self):
        e = self.lancer(intervalle=0.05)
        e.publier("🎧 Patou a lancé un appel dans Salon")
        self.assertEqual(self.webhook.attendre_lignes(1), ["🎧 Patou a lancé un appel dans Salon"])
        self.assertEqual(self.webhook.recus[0], {"content": "🎧 Patou a lancé un appel dans Salon",
                                                 "allowed_mentions": {"parse": []}})
        entetes = self.webhook.entetes[0]
        self.assertEqual(entetes["content-type"], "application/json")
        self.assertTrue(entetes["user-agent"].startswith("pont-discord/"))

    def test_vrai_429_puis_reprise(self):
        e = self.lancer((429, {"Retry-After": "0.4"}, b'{"retry_after": 0.4}'), intervalle=0.05)
        debut = time.monotonic()
        with self.assertLogs("pont.discord", level="WARNING") as journaux:
            e.publier("après le 429")
            self.assertEqual(self.webhook.attendre_lignes(1), ["après le 429"])
        self.assertGreaterEqual(time.monotonic() - debut, 0.4)
        self.assertEqual(len(self.webhook.entetes), 2)  # un refus, puis un envoi accepté
        self.assertNotIn(JETON_SECRET, "\n".join(journaux.output))

    def test_debit_reel(self):
        e = self.lancer(intervalle=0.3)
        e.publier("premier")
        self.webhook.attendre_lignes(1)
        debut = time.monotonic()
        e.publier("deuxième")
        self.assertEqual(self.webhook.attendre_lignes(2), ["premier", "deuxième"])
        self.assertGreaterEqual(time.monotonic() - debut, 0.2)

    def test_arret_propre_envoie_le_reste_et_ne_laisse_aucun_fil(self):
        e = self.lancer(intervalle=5.0)
        e.publier("un")
        self.webhook.attendre_lignes(1)
        e.publier("deux")   # devrait attendre 5 s…
        e.publier("trois")
        debut = time.monotonic()
        e.arreter()         # … mais l'arrêt envoie tout de suite ce qui reste
        self.assertLess(time.monotonic() - debut, 3.0)
        self.assertEqual(self.webhook.lignes(), ["un", "deux", "trois"])
        self.webhook.fermer()
        self.assertEqual(set(threading.enumerate()) - self.fils_avant, set())

    def test_discord_injoignable_a_l_arret(self):
        webhook = FauxWebhook()
        webhook.fermer()  # plus personne n'écoute sur ce port
        e = Expediteur(webhook.url, intervalle=0.05)
        with self.assertLogs("pont.discord", level="WARNING") as journaux:
            e.demarrer()
            e.publier("perdu")
            time.sleep(0.3)
            e.arreter()
        self.assertNotIn(JETON_SECRET, "\n".join(journaux.output))
        self.assertEqual(set(threading.enumerate()) - self.fils_avant, set())


if __name__ == "__main__":
    unittest.main()
