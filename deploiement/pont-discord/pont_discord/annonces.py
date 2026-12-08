"""Logique des annonces : suit l'état du serveur Mumble et fabrique les phrases pour Discord.

Aucun accès réseau ici : on donne des messages Mumble décodés, on récupère des
lignes de texte prêtes à publier. C'est ce qui rend cette partie facile à tester.
"""

import re
from html.parser import HTMLParser

from . import mumble
from .protobuf import Message, entier, entiers, texte

LONGUEUR_MAX_MESSAGE = 1500
LONGUEUR_MAX_NOM = 64
SALON_RACINE = 0
_ESPACE_INVISIBLE = "​"  # « espace sans chasse » : casse une mention sans se voir

_BLOCS = frozenset({"p", "div", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6",
                    "blockquote", "pre", "ul", "ol", "table"})
_INVISIBLES = frozenset({"script", "style", "head", "title"})


class _ExtracteurTexte(HTMLParser):
    """Transforme le HTML d'un message Mumble en texte brut."""

    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.morceaux: list[str] = []
        self._masque = 0  # profondeur dans une balise au contenu invisible
        self._liens: list[tuple[str, int]] = []

    def handle_starttag(self, tag, attrs):
        if tag in _INVISIBLES:
            self._masque += 1
        elif self._masque:
            return
        elif tag == "img":
            self.morceaux.append("[image]")
        elif tag == "br" or tag in _BLOCS:
            self.morceaux.append("\n")
        elif tag == "a":
            self._liens.append((dict(attrs).get("href") or "", len(self.morceaux)))

    def handle_endtag(self, tag):
        if tag in _INVISIBLES:
            self._masque = max(0, self._masque - 1)
        elif self._masque:
            return
        elif tag in _BLOCS:
            self.morceaux.append("\n")
        elif tag == "a" and self._liens:
            adresse, debut = self._liens.pop()
            libelle = "".join(self.morceaux[debut:])
            # Un lien dont le texte cache l'adresse : on montre aussi l'adresse.
            if adresse.startswith(("http://", "https://")) and adresse not in libelle:
                self.morceaux.append(f" ({adresse})")

    def handle_data(self, data):
        if not self._masque:
            self.morceaux.append(data)


def nettoyer_html(html: str) -> str:
    """HTML → texte : balises retirées, entités décodées, images → « [image] », lignes vides ôtées."""
    extracteur = _ExtracteurTexte()
    extracteur.feed(html)
    extracteur.close()
    brut = "".join(extracteur.morceaux).replace("\r", "\n").replace("\x00", "")
    lignes = (re.sub(r"[ \t\xa0]+", " ", ligne).strip() for ligne in brut.split("\n"))
    return "\n".join(ligne for ligne in lignes if ligne)


def neutraliser_mentions(chaine: str) -> str:
    """Rend inoffensifs @everyone, @here et les mentions <@id>, <@&id>, <#id>.

    Deuxième barrière : le webhook est aussi envoyé avec allowed_mentions vide.
    """
    chaine = re.sub(r"@(?=everyone|here)", "@" + _ESPACE_INVISIBLE, chaine, flags=re.IGNORECASE)
    return re.sub(r"<(?=[@#])", "<" + _ESPACE_INVISIBLE, chaine)


def tronquer(chaine: str, maximum: int) -> str:
    return chaine if len(chaine) <= maximum else chaine[:maximum - 1] + "…"


def assainir_nom(nom: str) -> str:
    """Pseudo ou nom de salon sur une ligne, sans mise en forme Discord ni mention."""
    nom = tronquer(" ".join(nom.split()), LONGUEUR_MAX_NOM)
    return neutraliser_mentions(re.sub(r"([\\*_~`|>\[\]()#])", r"\\\1", nom))


class Annonceur:
    """Mémorise qui est dans quel salon et décide quoi annoncer."""

    def __init__(self, ignorer_racine: bool = True, annoncer_messages: bool = True) -> None:
        self.ignorer_racine = ignorer_racine
        self.annoncer_messages = annoncer_messages
        self.reinitialiser()

    def reinitialiser(self) -> None:
        """À appeler à chaque (re)connexion : on repart d'un état vide et muet."""
        self.salons: dict[int, str] = {}
        self.utilisateurs: dict[int, list] = {}  # session → [pseudo, salon]
        self.session_bot: int | None = None
        # Tant que le serveur n'a pas fini d'envoyer l'état initial (ServerSync),
        # on apprend sans rien annoncer : les gens déjà présents ne sont pas une nouvelle.
        self.synchronise = False

    def traiter(self, type_: int, message: Message) -> list[str]:
        """Met l'état à jour avec un message Mumble ; renvoie les annonces à publier."""
        if type_ == mumble.CHANNELSTATE:
            numero, nom = entier(message, 1), texte(message, 3)
            if numero is not None and nom:
                self.salons[numero] = nom
        elif type_ == mumble.CHANNELREMOVE:
            self.salons.pop(entier(message, 1, -1), None)
        elif type_ == mumble.SERVERSYNC:
            self.session_bot = entier(message, 1)
            self.synchronise = True
        elif type_ == mumble.USERSTATE:
            return self._etat_utilisateur(message)
        elif type_ == mumble.USERREMOVE:
            session = entier(message, 1)
            parti = self.utilisateurs.pop(session, None)
            if parti and self.synchronise and session != self.session_bot:
                return self._depart(parti[1])
        elif type_ == mumble.TEXTMESSAGE:
            return self._message_texte(message)
        return []

    def _etat_utilisateur(self, message: Message) -> list[str]:
        session = entier(message, 1)
        if session is None:
            return []
        nom, salon = texte(message, 3), entier(message, 5)
        connu = self.utilisateurs.get(session)
        if connu is None:  # nouvelle connexion au serveur (salon absent = racine)
            salon = SALON_RACINE if salon is None else salon
            self.utilisateurs[session] = [nom or f"Utilisateur {session}", salon]
            ancien = None
        else:
            if nom:
                connu[0] = nom
            ancien = connu[1]
            if salon is None or salon == ancien:
                return []  # simple changement d'état (micro coupé, etc.)
            connu[1] = salon
        if not self.synchronise or session == self.session_bot:
            return []
        annonces = [] if ancien is None else self._depart(ancien)
        return annonces + self._arrivee(session, salon)

    def _occupants(self, salon: int) -> int:
        """Nombre de personnes dans un salon, sans compter le bot."""
        return sum(1 for session, (_, ou) in self.utilisateurs.items()
                   if ou == salon and session != self.session_bot)

    def _ignore(self, salon: int) -> bool:
        return self.ignorer_racine and salon == SALON_RACINE

    def _nom_salon(self, salon: int) -> str:
        return assainir_nom(self.salons.get(salon, f"salon {salon}"))

    def _arrivee(self, session: int, salon: int) -> list[str]:
        if self._ignore(salon):
            return []
        nom, presents = assainir_nom(self.utilisateurs[session][0]), self._occupants(salon)
        if presents <= 1:
            return [f"🎧 {nom} a lancé un appel dans {self._nom_salon(salon)}"]
        return [f"➕ {nom} a rejoint {self._nom_salon(salon)} ({presents} personnes)"]

    def _depart(self, salon: int) -> list[str]:
        if self._ignore(salon) or self._occupants(salon) > 0:
            return []
        return [f"👋 L'appel dans {self._nom_salon(salon)} est terminé"]

    def _message_texte(self, message: Message) -> list[str]:
        auteur = entier(message, 1)
        if not self.annoncer_messages or not self.synchronise:
            return []
        if auteur is None or auteur == self.session_bot or auteur not in self.utilisateurs:
            return []  # message du serveur, du bot lui-même ou d'un inconnu
        salons = entiers(message, 3) + entiers(message, 4)  # salons visés + arborescences visées
        if not salons:
            return []  # message privé adressé au bot : on ne le relaie pas
        contenu = nettoyer_html(texte(message, 5))
        if not contenu:
            return []
        contenu = tronquer(neutraliser_mentions(contenu), LONGUEUR_MAX_MESSAGE)
        nom = assainir_nom(self.utilisateurs[auteur][0])
        return [f"💬 {nom} ({self._nom_salon(salons[0])}) : {contenu}"]
