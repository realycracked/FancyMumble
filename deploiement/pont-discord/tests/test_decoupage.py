"""Découpage du flux TCP en messages Mumble, empreintes et certificat du bot."""

import os
import shutil
import socket
import stat
import tempfile
import time
import unittest
from pathlib import Path

from pont_discord import mumble, protobuf
from pont_discord.mumble import Decoupeur, encadrer


class TestDecoupeur(unittest.TestCase):
    def test_entete(self):
        self.assertEqual(encadrer(9, b"abc"), b"\x00\x09\x00\x00\x00\x03abc")
        self.assertEqual(encadrer(3, b""), b"\x00\x03\x00\x00\x00\x00")

    def test_message_entier(self):
        self.assertEqual(Decoupeur().alimenter(encadrer(11, b"bonjour")), [(11, b"bonjour")])

    def test_plusieurs_messages_dans_un_morceau(self):
        flux = encadrer(7, b"salon") + encadrer(3, b"") + encadrer(9, b"x" * 300)
        self.assertEqual(Decoupeur().alimenter(flux), [(7, b"salon"), (3, b""), (9, b"x" * 300)])

    def test_message_coupe_octet_par_octet(self):
        flux = encadrer(9, b"utilisateur") + encadrer(11, b"texte")
        decoupeur, recus = Decoupeur(), []
        for i in range(len(flux)):
            recus += decoupeur.alimenter(flux[i:i + 1])
        self.assertEqual(recus, [(9, b"utilisateur"), (11, b"texte")])

    def test_coupures_a_tous_les_endroits(self):
        flux = encadrer(5, b"abc") + encadrer(1, b"\x80" * 40) + encadrer(8, b"z")
        attendu = [(5, b"abc"), (1, b"\x80" * 40), (8, b"z")]
        for coupe in range(len(flux) + 1):
            decoupeur = Decoupeur()
            recus = decoupeur.alimenter(flux[:coupe]) + decoupeur.alimenter(flux[coupe:])
            self.assertEqual(recus, attendu, coupe)

    def test_fin_d_un_message_et_debut_du_suivant(self):
        a, b = encadrer(7, b"premier"), encadrer(9, b"second")
        decoupeur = Decoupeur()
        self.assertEqual(decoupeur.alimenter(a + b[:4]), [(7, b"premier")])
        self.assertEqual(decoupeur.alimenter(b[4:]), [(9, b"second")])
        self.assertEqual(decoupeur.alimenter(b""), [])

    def test_message_trop_gros_refuse(self):
        with self.assertRaises(mumble.ErreurProtocole):
            Decoupeur().alimenter(b"\x00\x09\xff\xff\xff\xff")


class TestLectureClient(unittest.TestCase):
    """Le client lit sur une paire de sockets locales (sans TLS) jouant le rôle du serveur."""

    def setUp(self):
        self.client = mumble.ClientMumble("exemple.invalid", 64738, "Annonces")
        self.client._sock, self.serveur = socket.socketpair()
        self.client._dernier_ping = self.client.derniere_reception = time.monotonic()
        self.addCleanup(self.serveur.close)
        self.addCleanup(self.client.fermer)

    def test_audio_et_types_inconnus_ignores(self):
        self.serveur.sendall(encadrer(mumble.UDPTUNNEL, b"\x80\xff\xff\xff")       # audio : ignoré
                             + encadrer(15, b"\xff\xff")                           # CryptSetup : ignoré
                             + encadrer(mumble.USERSTATE, protobuf.encoder([(1, 4), (3, "Léo")]))
                             + encadrer(999, b"n'importe quoi"))
        (recu,) = self.client.lire(1.0)
        self.assertEqual(recu[0], mumble.USERSTATE)
        self.assertEqual(protobuf.texte(recu[1], 3), "Léo")

    def test_rien_a_lire_puis_message_en_deux_morceaux(self):
        self.assertEqual(self.client.lire(0.05), [])
        trame = encadrer(mumble.TEXTMESSAGE, protobuf.encoder([(1, 2), (5, "bonjour")]))
        self.serveur.sendall(trame[:9])
        self.assertEqual(self.client.lire(0.2), [])
        self.serveur.sendall(trame[9:])
        ((type_, message),) = self.client.lire(1.0)
        self.assertEqual((type_, protobuf.texte(message, 5)), (mumble.TEXTMESSAGE, "bonjour"))

    def test_connexion_fermee_ou_message_illisible(self):
        self.serveur.sendall(encadrer(mumble.USERSTATE, b"\x0a\x7f"))  # protobuf tronqué
        with self.assertRaises(mumble.ErreurProtocole):
            self.client.lire(1.0)
        self.serveur.close()
        with self.assertRaises(ConnectionError):
            self.client.lire(1.0)
        self.client.fermer()
        with self.assertRaises(ConnectionError):
            self.client.lire(0.1)

    def test_ping_regulier_et_detection_du_silence(self):
        self.client.entretenir()                       # trop tôt : rien n'est envoyé
        self.serveur.settimeout(0.05)
        with self.assertRaises(TimeoutError):
            self.serveur.recv(100)
        self.client._dernier_ping -= mumble.INTERVALLE_PING + 1
        self.client.entretenir()
        ((type_, charge),) = Decoupeur().alimenter(self.serveur.recv(100))
        self.assertEqual(type_, mumble.PING)
        self.assertGreater(protobuf.entier(protobuf.decoder(charge), 1), 0)
        self.client.derniere_reception -= mumble.SILENCE_MAX + 1
        with self.assertRaises(TimeoutError):
            self.client.entretenir()


class TestEmpreinte(unittest.TestCase):
    def test_normalisation(self):
        self.assertEqual(mumble.normaliser_empreinte(" AB:cd:01 ef\n"), "abcd01ef")
        self.assertEqual(mumble.normaliser_empreinte(""), "")


@unittest.skipUnless(shutil.which("openssl"), "commande openssl absente")
class TestCertificat(unittest.TestCase):
    def test_creation_puis_reutilisation(self):
        with tempfile.TemporaryDirectory() as tmp:
            dossier = Path(tmp) / "data"
            certificat, cle = mumble.assurer_certificat(dossier)
            self.assertIn("BEGIN CERTIFICATE", certificat.read_text())
            self.assertIn("PRIVATE KEY", cle.read_text())
            self.assertEqual(stat.S_IMODE(os.stat(cle).st_mode), 0o600)
            contenu = certificat.read_bytes()
            # Deuxième appel : le certificat est persistant, il n'est pas régénéré.
            self.assertEqual(mumble.assurer_certificat(dossier), (certificat, cle))
            self.assertEqual(certificat.read_bytes(), contenu)
            self.assertEqual(sorted(p.name for p in dossier.iterdir()),
                             ["certificat.pem", "cle.pem"])


if __name__ == "__main__":
    unittest.main()
