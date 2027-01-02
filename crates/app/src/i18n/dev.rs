use super::texts;

texts! {
    TOOLS = "Developer tools" | "Outils de développement";
    TOOLS_DETAIL = "Requests, events and extensions, at the bottom of the window (Ctrl+Shift+I)." | "Requêtes, évènements et extensions, en bas de la fenêtre (Ctrl+Maj+I).";
    OVERLAY = "Performance overlay" | "Mesures de performance";
    OVERLAY_DETAIL = "Frames, memory, processor, latency and the call if there is one, in a corner. Measured once a second while shown (Ctrl+Shift+P)." | "Images, mémoire, processeur, latence et appel s’il y en a un, dans un coin. Mesurées chaque seconde tant qu’elles sont affichées (Ctrl+Maj+P).";
    CLOSE = "Close" | "Fermer";

    MEMORY = "Memory" | "Mémoire";
    PRIVATE_MEMORY = "of its own" | "propre";
    CPU = "Processor" | "Processeur";
    MESSAGES = "Messages" | "Messages";
    PEOPLE = "People" | "Personnes";
    CHANNELS = "Channels" | "Salons";
    KEPT = "Deleted kept" | "Supprimés gardés";
    INSPECTOR = "Inspector" | "Inspecteur";

    NETWORK = "Network" | "Réseau";
    ALL = "All" | "Tout";
    REST = "Requests" | "Requêtes";
    GATEWAY = "Events" | "Évènements";
    ERRORS = "Errors" | "Erreurs";
    FILTER = "Filter by path or event" | "Filtrer par chemin ou évènement";
    PAUSE = "Pause" | "Mettre en pause";
    RESUME = "Resume" | "Reprendre";
    CLEAR = "Clear" | "Effacer";
    LIMITS = "Rate limits" | "Limites de débit";
    NO_LIMIT = "No limit announced by the servers is in force." | "Aucune limite annoncée par les serveurs n’est en vigueur.";
    limit(remaining, limit, seconds) = "{remaining} of {limit} left, back in {seconds} s" | "{remaining} sur {limit}, de retour dans {seconds} s";
    NOTHING = "Nothing yet. What happens from now on shows here." | "Rien pour l’instant. Ce qui se passe à partir de maintenant s’affiche ici.";
    SELECT = "Select a line to see its content. Tokens and passwords are always masked." | "Choisissez une ligne pour voir son contenu. Les jetons et mots de passe sont toujours masqués.";
    SENT = "Sent" | "Envoyé";
    RECEIVED = "Received" | "Reçu";
    NO_CONTENT = "No content, or content that is a secret as a whole." | "Pas de contenu, ou un contenu entièrement secret.";
    attempt(n) = "Attempt {n}" | "Tentative {n}";

    CONSOLE = "Extensions" | "Extensions";
    EVERY = "All of them" | "Toutes";
    NO_EXTENSION = "No extension is installed." | "Aucune extension n’est installée.";
    NO_LOG = "Extensions wrote nothing." | "Les extensions n’ont rien écrit.";
    calls(count) = "{count} calls" | "{count} appels";
    timing(total, average, longest) = "{total} in all, {average} on average, {longest} at most" | "{total} en tout, {average} en moyenne, {longest} au plus";
    failures(count) = "{count} failures" | "{count} échecs";
    STOPPED = "stopped" | "arrêtée";
    RELOAD = "Reload" | "Recharger";
    LOAD = "Load a folder…" | "Charger un dossier…";

    RAW = "Raw data" | "Données brutes";
    COPY_JSON = "Copy as JSON" | "Copier en JSON";
    PERMISSIONS = "Permissions and their source…" | "Permissions et leur source…";
    created(time) = "Created {time}" | "Créé le {time}";
    permissions_of(name) = "Permissions of {name}" | "Permissions de {name}";
    SEARCH = "Filter" | "Filtrer";
    ONLY_HELD = "Only those granted" | "Seulement celles accordées";
    BY_OWNER = "owner of the server" | "propriétaire du serveur";
    by_admin(role) = "administrator, by {role}" | "administrateur, par {role}";
    by_roles(roles) = "by {roles}" | "par {roles}";
    CHANNEL_EVERYONE = "this channel, for everyone" | "ce salon, pour tout le monde";
    channel_roles(roles) = "this channel, for {roles}" | "ce salon, pour {roles}";
    CHANNEL_MEMBER = "this channel, for this person" | "ce salon, pour cette personne";
    BY_PRIVATE = "private conversation" | "conversation privée";
    BY_TIMEOUT = "timed out" | "exclusion temporaire";
    BY_PENDING = "taken away until the rules are accepted" | "retirée tant que les règles ne sont pas acceptées";
    BY_NOTHING = "nothing gives it" | "rien ne la donne";
}
