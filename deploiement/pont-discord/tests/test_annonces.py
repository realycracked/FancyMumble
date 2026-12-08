"""Nettoyage du texte, neutralisation des mentions et logique des annonces."""

import unittest

from pont_discord import mumble
from pont_discord.annonces import (Annonceur, assainir_nom, nettoyer_html,
                                   neutraliser_mentions, tronquer)
from pont_discord.protobuf import decoder, encoder

ZW = "​"


def msg(*champs):
    """Fabrique un message décodé, comme s'il venait du réseau."""
    return decoder(encoder(champs))


class TestNettoyageHtml(unittest.TestCase):
    def test_texte_simple_et_balises(self):
        self.assertEqual(nettoyer_html("bonjour"), "bonjour")
        self.assertEqual(nettoyer_html("<b>Salut</b> <i>à  tous</i>"), "Salut à tous")
        self.assertEqual(nettoyer_html('<span style="color:red">rouge</span>'), "rouge")

    def test_entites(self):
        self.assertEqual(nettoyer_html("a &lt; b &amp;&amp; c &gt; d &eacute;&#233;&nbsp;!"),
                         "a < b && c > d éé !")

    def test_chevrons_qui_ne_sont_pas_des_balises(self):
        self.assertEqual(nettoyer_html("1 < 2 et 3<4, je t'aime <3"), "1 < 2 et 3<4, je t'aime <3")

    def test_retours_a_la_ligne(self):
        self.assertEqual(nettoyer_html("un<br>deux<br/>trois"), "un\ndeux\ntrois")
        self.assertEqual(nettoyer_html("<p>un</p><p>deux</p>\n\n\n<div>trois</div>"),
                         "un\ndeux\ntrois")

    def test_images(self):
        html = 'regarde <img src="data:image/png;base64,' + "A" * 5000 + '"/> et <IMG SRC="x">'
        self.assertEqual(nettoyer_html(html), "regarde [image] et [image]")

    def test_liens(self):
        self.assertEqual(nettoyer_html('<a href="https://exemple.fr/a_b">https://exemple.fr/a_b</a>'),
                         "https://exemple.fr/a_b")
        self.assertEqual(nettoyer_html('voir <a href="https://exemple.fr">ce site</a> !'),
                         "voir ce site (https://exemple.fr) !")
        self.assertEqual(nettoyer_html('<a href="javascript:alert(1)">clic</a>'), "clic")

    def test_scripts_et_styles_retires(self):
        self.assertEqual(nettoyer_html("avant<script>alert('x')</script><style>p{}</style>après"),
                         "avantaprès")

    def test_html_bancal_sans_erreur(self):
        self.assertEqual(nettoyer_html("<b>pas fermé"), "pas fermé")
        self.assertEqual(nettoyer_html("</i>fermé sans ouvrir</a>"), "fermé sans ouvrir")
        self.assertEqual(nettoyer_html("<p><img></p>"), "[image]")
        self.assertEqual(nettoyer_html("  <br> \n "), "")

    def test_troncature(self):
        self.assertEqual(tronquer("abc", 3), "abc")
        self.assertEqual(tronquer("abcd", 3), "ab…")


class TestMentions(unittest.TestCase):
    def test_everyone_et_here(self):
        self.assertEqual(neutraliser_mentions("@everyone debout"), f"@{ZW}everyone debout")
        self.assertEqual(neutraliser_mentions("@here @HERE @Everyone"),
                         f"@{ZW}here @{ZW}HERE @{ZW}Everyone")
        self.assertNotIn("@everyone", neutraliser_mentions("@@everyone@everyone"))

    def test_mentions_par_identifiant(self):
        self.assertEqual(neutraliser_mentions("<@123> <@!123> <@&456> <#789>"),
                         f"<{ZW}@123> <{ZW}@!123> <{ZW}@&456> <{ZW}#789>")

    def test_texte_ordinaire_intact(self):
        for intact in ("a@b.fr", "https://exemple.fr/@moi", "1 < 2", "prix : 5 €"):
            self.assertEqual(neutraliser_mentions(intact), intact)

    def test_noms(self):
        self.assertEqual(assainir_nom("  Pa\ntou  "), "Pa tou")
        self.assertEqual(assainir_nom("**gras** _x_ `c`"), r"\*\*gras\*\* \_x\_ \`c\`")
        self.assertEqual(assainir_nom("@everyone"), f"@{ZW}everyone")
        self.assertEqual(len(assainir_nom("x" * 500)), 64)


class TestAnnonces(unittest.TestCase):
    """Serveur fictif : salon 0 « Root », salon 1 « Salon », salon 2 « Jeux » ; le bot = session 1."""

    def setUp(self):
        self.a = Annonceur()
        self.etat_initial()

    def etat_initial(self, deja_la=()):
        a = self.a
        self.assertEqual(a.traiter(mumble.CHANNELSTATE, msg((1, 0), (3, "Root"))), [])
        self.assertEqual(a.traiter(mumble.CHANNELSTATE, msg((1, 1), (2, 0), (3, "Salon"))), [])
        self.assertEqual(a.traiter(mumble.CHANNELSTATE, msg((1, 2), (2, 0), (3, "Jeux"))), [])
        for session, nom, salon in deja_la:
            self.assertEqual(a.traiter(mumble.USERSTATE, msg((1, session), (3, nom), (5, salon))), [])
        self.assertEqual(a.traiter(mumble.USERSTATE, msg((1, 1), (3, "Annonces"), (5, 0))), [])
        self.assertEqual(a.traiter(mumble.SERVERSYNC, msg((1, 1), (3, "Bienvenue"))), [])

    def arrive(self, session, nom, salon=None):
        champs = [(1, session), (3, nom)] + ([] if salon is None else [(5, salon)])
        return self.a.traiter(mumble.USERSTATE, msg(*champs))

    def va(self, session, salon):
        return self.a.traiter(mumble.USERSTATE, msg((1, session), (2, session), (5, salon)))

    def part(self, session):
        return self.a.traiter(mumble.USERREMOVE, msg((1, session)))

    def dit(self, session, html, salon=1):
        return self.a.traiter(mumble.TEXTMESSAGE, msg((1, session), (3, salon), (5, html)))

    def test_scenario_complet(self):
        self.assertEqual(self.arrive(2, "Patou", 0), [])  # simple connexion au serveur
        self.assertEqual(self.va(2, 1), ["🎧 Patou a lancé un appel dans Salon"])
        self.assertEqual(self.arrive(3, "Léo", 0), [])
        self.assertEqual(self.va(3, 1), ["➕ Léo a rejoint Salon (2 personnes)"])
        self.assertEqual(self.arrive(4, "Mia", 0), [])
        self.assertEqual(self.va(4, 1), ["➕ Mia a rejoint Salon (3 personnes)"])
        self.assertEqual(self.va(2, 0), [])               # il reste du monde
        self.assertEqual(self.part(3), [])                # déconnexion, il reste Mia
        self.assertEqual(self.va(4, 0), ["👋 L'appel dans Salon est terminé"])
        self.assertEqual(self.part(4), [])                # déconnexion depuis la racine
        self.assertEqual(self.part(2), [])

    def test_deconnexion_du_dernier_termine_l_appel(self):
        self.arrive(2, "Patou", 0)
        self.va(2, 1)
        self.assertEqual(self.part(2), ["👋 L'appel dans Salon est terminé"])

    def test_passage_d_un_salon_a_l_autre(self):
        self.arrive(2, "Patou", 0)
        self.va(2, 1)
        self.assertEqual(self.va(2, 2), ["👋 L'appel dans Salon est terminé",
                                        "🎧 Patou a lancé un appel dans Jeux"])

    def test_connexion_directe_dans_un_salon(self):
        self.assertEqual(self.arrive(2, "Patou", 1), ["🎧 Patou a lancé un appel dans Salon"])

    def test_etat_initial_non_annonce(self):
        self.a = Annonceur()
        self.etat_initial(deja_la=[(7, "Patou", 1), (8, "Léo", 1)])
        self.assertTrue(self.a.synchronise)
        # … mais l'état initial est bien connu : le suivant est le troisième.
        self.arrive(9, "Mia", 0)
        self.assertEqual(self.va(9, 1), ["➕ Mia a rejoint Salon (3 personnes)"])

    def test_bot_ignore(self):
        self.assertEqual(self.va(1, 1), [])               # le bot entre dans Salon
        self.arrive(2, "Patou", 0)
        # Le bot ne compte pas : Patou « lance » l'appel et il est seul.
        self.assertEqual(self.va(2, 1), ["🎧 Patou a lancé un appel dans Salon"])
        self.assertEqual(self.va(2, 0), ["👋 L'appel dans Salon est terminé"])
        self.assertEqual(self.va(1, 0), [])
        self.assertEqual(self.dit(1, "moi, le bot"), [])
        self.assertEqual(self.part(1), [])

    def test_changements_d_etat_sans_changement_de_salon(self):
        self.arrive(2, "Patou", 0)
        self.va(2, 1)
        self.assertEqual(self.a.traiter(mumble.USERSTATE, msg((1, 2), (9, True))), [])  # micro coupé
        self.assertEqual(self.va(2, 1), [])                                              # même salon
        self.assertEqual(self.a.traiter(mumble.USERSTATE, msg((3, "sans session"))), [])
        self.assertEqual(self.part(99), [])                                              # inconnu

    def test_salon_racine_configurable(self):
        self.assertEqual(self.arrive(2, "Patou", 0), [])
        self.assertEqual(self.part(2), [])
        self.a = Annonceur(ignorer_racine=False)
        self.etat_initial()
        self.assertEqual(self.arrive(2, "Patou"), ["🎧 Patou a lancé un appel dans Root"])
        self.assertEqual(self.arrive(3, "Léo", 0), ["➕ Léo a rejoint Root (2 personnes)"])
        self.assertEqual(self.va(3, 1), ["🎧 Léo a lancé un appel dans Salon"])
        self.assertEqual(self.part(2), ["👋 L'appel dans Root est terminé"])

    def test_salons_renommes_crees_supprimes(self):
        self.a.traiter(mumble.CHANNELSTATE, msg((1, 1), (3, "Détente")))
        self.a.traiter(mumble.CHANNELSTATE, msg((1, 1), (5, "description seule")))  # nom inchangé
        self.arrive(2, "Patou", 0)
        self.assertEqual(self.va(2, 1), ["🎧 Patou a lancé un appel dans Détente"])
        self.a.traiter(mumble.CHANNELSTATE, msg((1, 5), (2, 0), (3, "Nouveau")))
        self.assertEqual(self.va(2, 5), ["👋 L'appel dans Détente est terminé",
                                        "🎧 Patou a lancé un appel dans Nouveau"])
        self.assertEqual(self.va(2, 0), ["👋 L'appel dans Nouveau est terminé"])
        self.assertEqual(self.a.traiter(mumble.CHANNELREMOVE, msg((1, 5))), [])
        self.assertNotIn(5, self.a.salons)
        self.assertEqual(self.va(2, 42), ["🎧 Patou a lancé un appel dans salon 42"])  # salon inconnu

    def test_messages_texte(self):
        self.arrive(2, "Patou", 1)
        self.assertEqual(self.dit(2, "<b>le</b> message"), ["💬 Patou (Salon) : le message"])
        self.assertEqual(self.dit(2, 'vu ? <img src="data:image/png;base64,AAAA">', salon=2),
                         ["💬 Patou (Jeux) : vu ? [image]"])
        self.assertEqual(self.dit(2, "<p> </p>"), [])  # vide après nettoyage
        # Message visant une arborescence (champ 4) plutôt qu'un salon (champ 3).
        self.assertEqual(self.a.traiter(mumble.TEXTMESSAGE, msg((1, 2), (4, 0), (5, "à tous"))),
                         ["💬 Patou (Root) : à tous"])
        # Message privé (adressé à une session), message du serveur (sans auteur), auteur inconnu.
        self.assertEqual(self.a.traiter(mumble.TEXTMESSAGE, msg((1, 2), (2, 1), (5, "secret"))), [])
        self.assertEqual(self.a.traiter(mumble.TEXTMESSAGE, msg((3, 1), (5, "serveur"))), [])
        self.assertEqual(self.dit(77, "fantôme"), [])

    def test_messages_texte_desactivables(self):
        self.a = Annonceur(annoncer_messages=False)
        self.etat_initial()
        self.assertEqual(self.arrive(2, "Patou", 1), ["🎧 Patou a lancé un appel dans Salon"])
        self.assertEqual(self.dit(2, "bonjour"), [])

    def test_message_long_tronque(self):
        self.arrive(2, "Patou", 1)
        (annonce,) = self.dit(2, "é" * 5000)
        prefixe = "💬 Patou (Salon) : "
        self.assertTrue(annonce.startswith(prefixe))
        self.assertEqual(len(annonce) - len(prefixe), 1500)
        self.assertTrue(annonce.endswith("é…"))
        self.assertLessEqual(len(annonce), 2000)  # limite de Discord

    def test_mentions_neutralisees_partout(self):
        self.a.traiter(mumble.CHANNELSTATE, msg((1, 1), (3, "@here")))
        self.arrive(2, "@everyone", 0)
        (lancement,) = self.va(2, 1)
        (texte,) = self.dit(2, "coucou @everyone et <@&123> &lt;@456&gt; @here")
        for annonce in (lancement, texte):
            for interdit in ("@everyone", "@here", "<@"):
                self.assertNotIn(interdit, annonce)
        self.assertEqual(texte, f"💬 @{ZW}everyone (@{ZW}here) : coucou @{ZW}everyone et "
                                f"<{ZW}@&123> <{ZW}@456> @{ZW}here")

    def test_reinitialisation_a_la_reconnexion(self):
        self.arrive(2, "Patou", 1)
        self.a.reinitialiser()
        self.assertFalse(self.a.synchronise)
        self.assertEqual(self.arrive(2, "Patou", 1), [])  # de nouveau l'état initial : muet
        self.assertEqual(self.dit(2, "trop tôt"), [])


if __name__ == "__main__":
    unittest.main()
