"""Lecture de la configuration dans les variables d'environnement."""

import unittest
from pathlib import Path

from pont_discord.pont import ErreurConfig, charger_config

from .utilitaires import JETON_SECRET

BASE = {"MUMBLE_HOST": "mumble.exemple.fr",
        "DISCORD_WEBHOOK_URL": f"https://discord.com/api/webhooks/1234/{JETON_SECRET}"}


class TestConfig(unittest.TestCase):
    def test_valeurs_par_defaut(self):
        c = charger_config(BASE)
        self.assertEqual((c.hote, c.port, c.pseudo, c.mot_de_passe), ("mumble.exemple.fr", 64738,
                                                                      "Annonces", ""))
        self.assertTrue(c.ignorer_racine and c.annoncer_messages and c.ecouter_salons)
        self.assertEqual((c.empreinte, c.salon, c.dossier_donnees), ("", "", Path("/data")))

    def test_valeurs_fournies(self):
        c = charger_config(BASE | {
            "MUMBLE_PORT": "12345", "MUMBLE_USERNAME": "Robot", "MUMBLE_PASSWORD": " mdp ",
            "IGNORER_SALON_RACINE": "non", "ANNONCER_MESSAGES": "Non", "ECOUTER_SALONS": "0",
            "MUMBLE_SALON": "Salon", "DOSSIER_DONNEES": "/tmp/x",
            "MUMBLE_CERT_FINGERPRINT": ":".join(["AB"] * 32)})
        self.assertEqual((c.port, c.pseudo, c.mot_de_passe), (12345, "Robot", " mdp "))
        self.assertFalse(c.ignorer_racine or c.annoncer_messages or c.ecouter_salons)
        self.assertEqual((c.empreinte, c.salon, c.dossier_donnees), ("ab" * 32, "Salon", Path("/tmp/x")))

    def test_oui_non(self):
        for valeur, attendu in (("oui", True), ("OUI", True), ("true", True), ("1", True),
                                ("non", False), ("false", False), ("", True)):
            self.assertIs(charger_config(BASE | {"IGNORER_SALON_RACINE": valeur}).ignorer_racine,
                          attendu, valeur)

    def test_erreurs(self):
        for env in ({"DISCORD_WEBHOOK_URL": BASE["DISCORD_WEBHOOK_URL"]},      # pas d'hôte
                    {"MUMBLE_HOST": "h"},                                       # pas de webhook
                    BASE | {"MUMBLE_PORT": "abc"}, BASE | {"MUMBLE_PORT": "70000"},
                    BASE | {"ANNONCER_MESSAGES": "peut-être"},
                    BASE | {"MUMBLE_CERT_FINGERPRINT": "abcd"}):
            with self.assertRaises(ErreurConfig):
                charger_config(env)

    def test_https_impose_hors_test(self):
        en_clair = BASE | {"DISCORD_WEBHOOK_URL": f"http://127.0.0.1:8080/{JETON_SECRET}"}
        with self.assertRaises(ErreurConfig) as contexte:
            charger_config(en_clair)
        self.assertNotIn(JETON_SECRET, str(contexte.exception))
        self.assertTrue(charger_config(en_clair | {"AUTORISER_WEBHOOK_HTTP": "oui"}).webhook)

    def test_secrets_absents_de_la_representation(self):
        c = charger_config(BASE | {"MUMBLE_PASSWORD": "mdp-serveur"})
        self.assertNotIn(JETON_SECRET, repr(c))
        self.assertNotIn("mdp-serveur", repr(c))


if __name__ == "__main__":
    unittest.main()
