"""Mini encodeur/décodeur protobuf, sans dépendance.

Limité à ce dont le pont a besoin : les varints (entiers, booléens) et les
champs « longueur-délimités » (texte, octets, entiers répétés compactés).
Les champs de taille fixe (32 et 64 bits) sont lus pour pouvoir être sautés.
Un message décodé est un simple dictionnaire {numéro de champ: [valeurs]} :
les champs que l'appelant ne connaît pas sont donc ignorés naturellement.
"""

from collections.abc import Iterable

VARINT, FIXE64, DELIMITE, FIXE32 = 0, 1, 2, 5
_MASQUE_64 = (1 << 64) - 1

Valeur = int | bytes
Message = dict[int, list[Valeur]]


def encoder_varint(n: int) -> bytes:
    """Encode un entier positif en varint (7 bits utiles par octet, poids faible d'abord)."""
    if n < 0 or n > _MASQUE_64:
        raise ValueError(f"varint hors limites : {n}")
    octets = bytearray()
    while n > 0x7F:
        octets.append((n & 0x7F) | 0x80)
        n >>= 7
    octets.append(n)
    return bytes(octets)


def lire_varint(donnees: bytes, pos: int) -> tuple[int, int]:
    """Lit un varint à la position donnée ; renvoie (valeur, position suivante)."""
    valeur = 0
    for decalage in range(0, 70, 7):  # 10 octets au plus pour 64 bits
        if pos >= len(donnees):
            raise ValueError("varint tronqué")
        octet = donnees[pos]
        pos += 1
        valeur |= (octet & 0x7F) << decalage
        if not octet & 0x80:
            return valeur & _MASQUE_64, pos
    raise ValueError("varint trop long")


def encoder(champs: Iterable[tuple[int, int | bool | str | bytes]]) -> bytes:
    """Encode une liste de (numéro de champ, valeur). Un champ répété = plusieurs entrées."""
    sortie = bytearray()
    for numero, valeur in champs:
        if isinstance(valeur, (bool, int)):
            sortie += encoder_varint((numero << 3) | VARINT) + encoder_varint(int(valeur))
            continue
        if isinstance(valeur, str):
            valeur = valeur.encode("utf-8")
        sortie += encoder_varint((numero << 3) | DELIMITE) + encoder_varint(len(valeur)) + valeur
    return bytes(sortie)


def decoder(donnees: bytes) -> Message:
    """Décode un message protobuf en {numéro: [valeurs]} (int ou bytes)."""
    message: Message = {}
    pos = 0
    while pos < len(donnees):
        cle, pos = lire_varint(donnees, pos)
        numero, type_fil = cle >> 3, cle & 7
        valeur: Valeur
        if type_fil == VARINT:
            valeur, pos = lire_varint(donnees, pos)
        elif type_fil == DELIMITE:
            longueur, pos = lire_varint(donnees, pos)
            if pos + longueur > len(donnees):
                raise ValueError("champ longueur-délimité tronqué")
            valeur = bytes(donnees[pos:pos + longueur])
            pos += longueur
        elif type_fil in (FIXE64, FIXE32):
            taille = 8 if type_fil == FIXE64 else 4
            if pos + taille > len(donnees):
                raise ValueError("champ de taille fixe tronqué")
            valeur = int.from_bytes(donnees[pos:pos + taille], "little")
            pos += taille
        else:
            raise ValueError(f"type de fil protobuf non géré : {type_fil}")
        if numero == 0:
            raise ValueError("numéro de champ nul")
        message.setdefault(numero, []).append(valeur)
    return message


def entier(message: Message, numero: int, defaut: int | None = None) -> int | None:
    """Dernière valeur entière du champ (règle protobuf), ou la valeur par défaut."""
    for valeur in reversed(message.get(numero, [])):
        if isinstance(valeur, int):
            return valeur
    return defaut


def texte(message: Message, numero: int, defaut: str = "") -> str:
    """Dernière valeur texte du champ, décodée en UTF-8 sans jamais lever d'erreur."""
    for valeur in reversed(message.get(numero, [])):
        if isinstance(valeur, bytes):
            return valeur.decode("utf-8", errors="replace")
    return defaut


def entiers(message: Message, numero: int) -> list[int]:
    """Toutes les valeurs d'un champ entier répété, qu'il soit compacté (packed) ou non."""
    resultat: list[int] = []
    for valeur in message.get(numero, []):
        if isinstance(valeur, int):
            resultat.append(valeur)
            continue
        pos = 0
        while pos < len(valeur):
            n, pos = lire_varint(valeur, pos)
            resultat.append(n)
    return resultat
