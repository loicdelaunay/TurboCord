//! Inviting people, joining, creating and finding guilds.

use super::texts;

texts! {
    invite_title(name) = "Invite friends to {name}" | "Inviter des amis dans {name}";
    to_channel(name) = "They arrive in #{name}." | "L’arrivée se fait dans #{name}.";
    FIND_FRIENDS = "Search for friends" | "Rechercher des amis";
    INVITE = "Invite" | "Inviter";
    SENT = "Sent" | "Envoyé";
    OR_LINK = "Or send a link" | "Ou envoyez un lien";
    COPY = "Copy" | "Copier";
    expires_in(delay) = "This link expires after {delay}." | "Ce lien expire après {delay}.";
    expires_in_uses(delay, uses) = "This link expires after {delay} or {uses} uses." | "Ce lien expire après {delay} ou {uses} utilisations.";
    NEVER_EXPIRES = "This link never expires." | "Ce lien n’expire jamais.";
    never_uses(uses) = "This link works {uses} times." | "Ce lien fonctionne {uses} fois.";
    EDIT_LINK = "Edit the link" | "Modifier le lien";
    LINK_SETTINGS = "Invitation link settings" | "Paramètres du lien d’invitation";
    EXPIRE_AFTER = "Expire after" | "Expire après";
    MAX_USES = "Maximum number of uses" | "Nombre maximal d’utilisations";
    NO_LIMIT = "No limit" | "Sans limite";
    uses(count) = "{count} uses" | "{count} utilisations";
    ONE_USE = "1 use" | "1 utilisation";
    TEMPORARY = "Grant temporary membership" | "Accorder un statut de membre temporaire";
    TEMPORARY_D = "They are removed when they disconnect, unless they were given a role." | "Ces membres sont retirés à leur déconnexion, sauf s’ils ont reçu un rôle.";
    GENERATE = "Generate a new link" | "Générer un nouveau lien";
    WITH_ACCOUNT = "Also lets people create their account" | "Permet aussi de créer un compte";
    with_account_d(name) = "{name} only accepts new accounts with an invitation from its administrators, and you are one of them." | "{name} n’accepte de nouveaux comptes que sur invitation de ses administrateurs, dont vous faites partie.";
    needs_account(name) = "Only for those who already have an account on {name}." | "Réservé à qui possède déjà un compte sur {name}.";

    JOIN_TITLE = "Join a server" | "Rejoindre un serveur";
    JOIN_TEXT = "Enter an invitation to join an existing server." | "Saisissez une invitation pour rejoindre un serveur existant.";
    LINK = "Invitation link" | "Lien d’invitation";
    LINK_HINT = "https://discord.gg/hTKzmak or https://chat.example.org/invite/hTKzmak" | "https://discord.gg/hTKzmak ou https://chat.exemple.fr/invite/hTKzmak";
    WHICH_ACCOUNT = "A code alone does not say where it comes from. Which server gave it?" | "Un code seul ne dit pas d’où il vient. De quel serveur s’agit-il ?";
    LOOK = "Next" | "Suivant";
    JOIN = "Join" | "Rejoindre";
    JOINED = "Joined" | "Rejoint";
    GO = "Go to the server" | "Aller au serveur";
    invited_by(name) = "Invited by {name}" | "Invitation de {name}";
    on_server(name) = "on {name}" | "sur {name}";
    online(count) = "{count} online" | "{count} en ligne";
    NO_ACCOUNT_YET = "You do not have an account on this server yet." | "Vous n’avez pas encore de compte sur ce serveur.";
    CREATE_ACCOUNT = "Create an account" | "Créer un compte";
    LOG_IN = "Log in" | "Se connecter";
    OFFICIAL_FIRST = "This is an invitation of official Discord. Add your Discord account first." | "C’est une invitation de Discord officiel. Ajoutez d’abord votre compte Discord.";

    CARD_TITLE = "You received an invitation to join a server" | "Vous avez reçu une invitation à rejoindre un serveur";
    CARD_SENT = "You sent an invitation to join a server" | "Vous avez envoyé une invitation à rejoindre un serveur";
    CARD_INVALID = "Invalid invitation" | "Invitation invalide";
    CARD_INVALID_D = "It may have expired, or you may not be allowed to join." | "Elle a peut-être expiré, ou vous n’avez pas le droit de rejoindre.";
    CARD_ELSEWHERE = "Invitation to another server" | "Invitation vers un autre serveur";
    SEE = "See the invitation" | "Voir l’invitation";

    CREATE_TITLE = "Create your server" | "Créer votre serveur";
    CREATE_TEXT = "Your server is where you and your friends hang out. Make yours and start talking." | "Votre serveur est l’endroit où vous retrouver entre amis. Créez le vôtre et lancez la discussion.";
    TEMPLATE_OWN = "Create my own" | "Créer le mien";
    TEMPLATES = "Start from a template" | "Partir d’un modèle";
    GAMING = "Gaming" | "Jeux";
    FRIENDS = "Friends" | "Amis";
    STUDY = "Study group" | "Groupe d’étude";
    SCHOOL = "School club" | "Club scolaire";
    CREATORS = "Artists and creators" | "Artistes et créateurs";
    COMMUNITY = "Local community" | "Communauté locale";
    CUSTOMIZE_TITLE = "Customise your server" | "Personnaliser votre serveur";
    CUSTOMIZE_TEXT = "Give it a name and an icon. You can always change them later." | "Donnez-lui un nom et une icône. Vous pourrez toujours les changer plus tard.";
    server_of(name) = "{name}’s server" | "Serveur de {name}";
    UPLOAD = "Add a picture" | "Ajouter une image";

    DISCOVER_TITLE = "Find your community" | "Trouvez votre communauté";
    directory_of(name) = "The servers that chose to be found on {name}. Join them without an invitation." | "Les serveurs qui ont choisi d’être visibles sur {name}. Rejoignez-les sans invitation.";
    DIRECTORY_EMPTY = "No server chose to be listed yet" | "Aucun serveur n’a encore choisi d’être visible";
    DIRECTORY_EMPTY_D = "An owner can do so in the settings of a server, under Overview." | "Un propriétaire peut le faire dans les paramètres d’un serveur, sous Vue d’ensemble.";
    DIRECTORY_OFFICIAL = "Discord’s directory is on its site" | "L’annuaire de Discord est sur son site";
    DIRECTORY_OFFICIAL_D = "Find a server there, then join it here with its invitation link." | "Trouvez-y un serveur, puis rejoignez-le ici avec son lien d’invitation.";
    OPEN_DIRECTORY = "Open the directory" | "Ouvrir l’annuaire";
    HAVE_INVITE = "I have an invitation" | "J’ai une invitation";
}
