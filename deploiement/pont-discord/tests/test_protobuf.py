"""Mini protobuf : varints, allers-retours, champs inconnus, données abîmées."""

import unittest

from pont_discord import protobuf as pb


class TestVarint(unittest.TestCase):
    def test_valeurs_de_reference(self):
        # Exemples de la documentation protobuf.
        self.assertEqual(pb.encoder_varint(0), b"\x00")
        self.assertEqual(pb.encoder_varint(1), b"\x01")
        self.assertEqual(pb.encoder_varint(127), b"\x7f")
        self.assertEqual(pb.encoder_varint(128), b"\x80\x01")
        self.assertEqual(pb.encoder_varint(150), b"\x96\x01")
        self.assertEqual(pb.encoder_varint(300), b"\xac\x02")

    def test_aller_retour_multi_octets(self):
        for n in (0, 1, 127, 128, 16383, 16384, 64738, 2**32 - 1, 2**32, 2**63, 2**64 - 1):
            code = pb.encoder_varint(n)
            self.assertEqual(pb.lire_varint(code, 0), (n, len(code)), n)
        self.assertEqual(len(pb.encoder_varint(2**64 - 1)), 10)

    def test_lecture_a_une_position(self):
        self.assertEqual(pb.lire_varint(b"\xff\x96\x01\x05", 1), (150, 3))

    def test_refus(self):
        for mauvais in (-1, 2**64):
            with self.assertRaises(ValueError):
                pb.encoder_varint(mauvais)
        with self.assertRaises(ValueError):
            pb.lire_varint(b"\x80\x80", 0)  # tronqué
        with self.assertRaises(ValueError):
            pb.lire_varint(b"\x80" * 11 + b"\x01", 0)  # trop long


class TestMessages(unittest.TestCase):
    def test_octets_de_reference(self):
        # Champ 1 = 150 → 08 96 01 ; champ 2 = "testing" → 12 07 …
        self.assertEqual(pb.encoder([(1, 150)]), b"\x08\x96\x01")
        self.assertEqual(pb.encoder([(2, "testing")]), b"\x12\x07testing")
        self.assertEqual(pb.encoder([(5, True)]), b"\x28\x01")

    def test_aller_retour(self):
        code = pb.encoder([(1, 42), (3, "Léo 🎧"), (5, 0), (9, True), (7, b"\x00\xff"),
                           (1000, "extension"), (21, 3), (21, 70000)])
        message = pb.decoder(code)
        self.assertEqual(pb.entier(message, 1), 42)
        self.assertEqual(pb.texte(message, 3), "Léo 🎧")
        self.assertEqual(pb.entier(message, 5), 0)
        self.assertEqual(pb.entier(message, 9), 1)
        self.assertEqual(message[7], [b"\x00\xff"])
        self.assertEqual(pb.texte(message, 1000), "extension")  # numéro de champ sur 2 octets
        self.assertEqual(pb.entiers(message, 21), [3, 70000])

    def test_champs_absents_et_valeurs_par_defaut(self):
        message = pb.decoder(pb.encoder([(1, 7)]))
        self.assertIsNone(pb.entier(message, 5))
        self.assertEqual(pb.entier(message, 5, 0), 0)
        self.assertEqual(pb.texte(message, 3), "")
        self.assertEqual(pb.entiers(message, 3), [])
        self.assertEqual(pb.decoder(b""), {})

    def test_champs_inconnus_ignores(self):
        # Un flottant 32 bits (champ 8), un fixe 64 bits (champ 9) et un champ inconnu (77)
        # entourent les champs utiles : ils ne doivent rien casser.
        code = (pb.encoder([(1, 5)]) + b"\x45" + b"\x00\x00\x80\x3f"
                + b"\x49" + b"\x01" * 8 + pb.encoder([(77, "???"), (3, "Patou")]))
        message = pb.decoder(code)
        self.assertEqual(pb.entier(message, 1), 5)
        self.assertEqual(pb.texte(message, 3), "Patou")
        self.assertEqual(message[8], [0x3F800000])

    def test_entiers_repetes_compactes(self):
        compacte = b"".join(pb.encoder_varint(n) for n in (1, 300, 70000))
        message = pb.decoder(pb.encoder([(3, compacte), (3, 9)]))
        self.assertEqual(pb.entiers(message, 3), [1, 300, 70000, 9])

    def test_dernier_gagne_et_types_inattendus(self):
        message = pb.decoder(pb.encoder([(1, 1), (1, 2), (3, "a"), (3, "b")]))
        self.assertEqual(pb.entier(message, 1), 2)
        self.assertEqual(pb.texte(message, 3), "b")
        # Un texte là où on attend un entier (ou l'inverse) : valeur par défaut, pas d'erreur.
        self.assertIsNone(pb.entier(message, 3))
        self.assertEqual(pb.texte(message, 1), "")

    def test_utf8_invalide_sans_erreur(self):
        self.assertEqual(pb.texte(pb.decoder(pb.encoder([(3, b"\xff\xfeA")])), 3), "��A")

    def test_donnees_abimees(self):
        for abime in (b"\x12\x07test",      # longueur annoncée plus grande que les données
                      b"\x08",              # varint manquant
                      b"\x0d\x01\x02",      # fixe 32 bits tronqué
                      b"\x0b",              # type de fil « groupe », non géré
                      b"\x00\x01"):         # numéro de champ nul
            with self.assertRaises(ValueError, msg=abime):
                pb.decoder(abime)


if __name__ == "__main__":
    unittest.main()
