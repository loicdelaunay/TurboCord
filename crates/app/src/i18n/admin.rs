//! Settings of a guild that official Discord has: AutoMod, questions for newcomers, rules to
//! accept, integrations, template, address of its own, figures.

use super::texts;

texts! {
    COMMUNITY = "Community" | "Communauté";
    AUTOMOD = "AutoMod" | "AutoMod";
    ONBOARDING = "Onboarding" | "Accueil";
    RULES = "Rules to accept" | "Règles à accepter";
    INTEGRATIONS = "Integrations" | "Intégrations";
    TEMPLATE = "Server template" | "Modèle de serveur";
    FIGURES = "Server insights" | "Statistiques";
    ADD_ROLE = "Add a role" | "Ajouter un rôle";
    ADD_CHANNEL = "Add a channel" | "Ajouter un salon";
    ADD_MEMBER = "Add a member" | "Ajouter un membre";
    of(count, max) = "{count} of {max}" | "{count} sur {max}";
    MOVE_UP = "Move up" | "Monter";
    MOVE_DOWN = "Move down" | "Descendre";

    // AutoMod.
    AUTOMOD_INTRO = "AutoMod looks at messages before they appear, and does what you choose with those that break a rule. Administrators and those who manage the server are never concerned." | "AutoMod examine les messages avant qu’ils n’apparaissent, et fait ce que vous choisissez de ceux qui enfreignent une règle. Les administrateurs et qui gère le serveur ne sont jamais concernés.";
    KEYWORD = "Block custom words" | "Bloquer des mots personnalisés";
    KEYWORD_D = "Messages with words or patterns of your choice." | "Les messages contenant les mots ou motifs de votre choix.";
    PROFILE = "Block words in member profile names" | "Bloquer des mots dans les noms de profil";
    PROFILE_D = "People whose user name, display name or nickname has words of your choice." | "Les personnes dont le nom d’utilisateur, le nom affiché ou le pseudo contient les mots de votre choix.";
    MENTIONS = "Block mention spam" | "Bloquer le spam de mentions";
    MENTIONS_D = "Messages that mention too many roles and people." | "Les messages qui mentionnent trop de rôles et de personnes.";
    SPAM = "Block suspected spam" | "Bloquer le contenu soupçonné d’être du spam";
    SPAM_D = "Messages that look like spam to Discord." | "Les messages qui ressemblent à du spam selon Discord.";
    PRESET = "Block commonly flagged words" | "Bloquer les mots souvent signalés";
    PRESET_D = "Lists of words made by Discord." | "Des listes de mots établies par Discord.";
    POLICY = "Content against the rules of the server" | "Contenu contraire aux règles du serveur";
    UNKNOWN_RULE = "A kind of rule that TurboCord does not know" | "Un type de règle que TurboCord ne connaît pas";
    CREATE_RULE = "Create rule" | "Créer une règle";
    BACK_TO_RULES = "All rules" | "Toutes les règles";
    RULE_NAME = "Rule name" | "Nom de la règle";
    numbered(name, number) = "{name} {number}" | "{name} {number}";
    RULE_ON = "Rule enabled" | "Règle activée";
    DELETE_RULE = "Delete rule" | "Supprimer la règle";
    delete_rule_title(name) = "Delete the rule {name}?" | "Supprimer la règle {name} ?";
    DELETE_RULE_TEXT = "AutoMod stops applying it at once. This cannot be undone." | "AutoMod cesse aussitôt de l’appliquer. C’est définitif.";
    WHAT_TO_LOOK_FOR = "What to look for" | "Ce qu’il faut chercher";
    WORDS = "Words or phrases, one per line" | "Mots ou expressions, un par ligne";
    WORDS_D = "Letter case does not count. “cat*” also finds “category”, “*cat” also finds “wildcat”, “*cat*” finds both." | "Les majuscules ne comptent pas. « chat* » trouve aussi « chaton », « *chat » trouve aussi « rachat », « *chat* » trouve les deux.";
    PATTERNS = "Regular expressions, one per line" | "Expressions régulières, une par ligne";
    PATTERNS_D = "In the syntax of the Rust language, which has no look-around." | "Dans la syntaxe du langage Rust, qui ne permet pas de regarder autour.";
    ALLOWED = "Words or phrases to allow, one per line" | "Mots ou expressions autorisés, un par ligne";
    ALLOWED_D = "Exceptions to what is above. “*” works here too." | "Des exceptions à ce qui précède. « * » fonctionne ici aussi.";
    too_many_lines(max) = "No more than {max} lines." | "Pas plus de {max} lignes.";
    too_long_line(max) = "No more than {max} characters in a line." | "Pas plus de {max} caractères par ligne.";
    SWEARING = "Swearing" | "Grossièretés";
    SEXUAL = "Sexual content" | "Contenu sexuel";
    SLURS = "Insults and slurs" | "Insultes et propos haineux";
    MENTION_LIMIT = "Mentions allowed in a message" | "Mentions autorisées par message";
    mention_limit_d(max) = "Of different roles and people, {max} at most." | "De rôles et de personnes différents, {max} au plus.";
    MENTION_RAID = "Detect mention raids" | "Détecter les raids de mentions";
    MENTION_RAID_D = "Blocks mentions for a while when there is an unusual number of them." | "Bloque les mentions pendant un moment quand leur nombre est inhabituel.";
    THEN = "What to do then" | "Ce qu’il faut faire alors";
    BLOCK = "Block the message" | "Bloquer le message";
    BLOCK_D = "It is not sent, and its author is told." | "Il n’est pas envoyé, et son auteur en est informé.";
    BLOCK_TEXT = "Custom message to its author (optional)" | "Message personnalisé à son auteur (facultatif)";
    ALERT = "Send an alert" | "Envoyer une alerte";
    ALERT_D = "What was written is repeated in a channel, for the moderators." | "Ce qui a été écrit est répété dans un salon, pour les modérateurs.";
    CHOOSE_CHANNEL = "Choose a channel" | "Choisir un salon";
    NEEDS_CHANNEL = "Choose the channel of the alerts." | "Choisissez le salon des alertes.";
    TIMEOUT = "Time out the member" | "Exclure temporairement le membre";
    TIMEOUT_D = "They can neither write nor speak for this long." | "Il ne peut ni écrire ni parler pendant cette durée.";
    FOR_4W = "4 weeks" | "4 semaines";
    QUARANTINE = "Block member interactions" | "Bloquer les interactions du membre";
    QUARANTINE_D = "They can neither write, react nor speak until their name changes." | "Il ne peut ni écrire, ni réagir, ni parler tant que son nom n’a pas changé.";
    NEEDS_MODERATE = "Only for those allowed to time out members." | "Réservé à qui peut exclure temporairement des membres.";
    EXCEPT = "Who is not concerned" | "Qui n’est pas concerné";
    EXEMPT_ROLES = "Roles" | "Rôles";
    EXEMPT_CHANNELS = "Channels" | "Salons";
    NEEDS_NAME = "Give the rule a name." | "Donnez un nom à la règle.";
    NEEDS_WORDS = "Write at least one word or one expression." | "Écrivez au moins un mot ou une expression.";
    NEEDS_LIST = "Choose at least one list of words." | "Choisissez au moins une liste de mots.";
    needs_limit(max) = "Choose a number of mentions from 1 to {max}." | "Choisissez un nombre de mentions entre 1 et {max}.";
    NEEDS_ACTION = "Choose at least one action." | "Choisissez au moins une action.";
    DOES_NOTHING = "Does nothing" | "Ne fait rien";
    SUM_BLOCK = "blocks" | "bloque";
    SUM_ALERT = "alerts" | "alerte";
    SUM_TIMEOUT = "times out" | "exclut";
    SUM_QUARANTINE = "isolates" | "isole";

    // Questions for newcomers.
    ONBOARDING_INTRO = "Newcomers answer a few questions, which give them roles and channels. Members can change their answers later under “Channels & Roles”." | "Les nouveaux répondent à quelques questions, qui leur donnent des rôles et des salons. Les membres peuvent changer leurs réponses plus tard dans « Salons et rôles ».";
    ONBOARDING_ON = "Ask newcomers" | "Interroger les nouveaux";
    ONBOARDING_ON_D = "As soon as they arrive." | "Dès leur arrivée.";
    BELOW = "The server does not meet the conditions yet: it takes more default channels, several of which let everyone write." | "Le serveur ne remplit pas encore les conditions : il faut davantage de salons par défaut, dont plusieurs où tout le monde peut écrire.";
    COUNTED = "Channels counted by Discord" | "Salons comptés par Discord";
    COUNTED_D = "It takes enough of them where everyone can read and write to ask newcomers." | "Il en faut assez où tout le monde peut lire et écrire pour interroger les nouveaux.";
    COUNTED_DEFAULT = "Default ones" | "Ceux par défaut";
    COUNTED_ALL = "Those of the questions too" | "Ceux des questions aussi";
    DEFAULT_CHANNELS = "Default channels" | "Salons par défaut";
    DEFAULT_CHANNELS_D = "Everyone sees them in their list, whatever they answer." | "Tout le monde les voit dans sa liste, quelles que soient ses réponses.";
    ON_ARRIVAL = "Asked on arrival" | "Posées à l’arrivée";
    LATER = "Only under “Channels & Roles”" | "Seulement dans « Salons et rôles »";
    ADD_QUESTION = "Add a question" | "Ajouter une question";
    EDIT_QUESTION = "Edit the question" | "Modifier la question";
    QUESTION = "Question" | "Question";
    REQUIRED = "An answer is required" | "Réponse obligatoire";
    SINGLE = "Only one answer" | "Une seule réponse";
    ARRIVAL = "Ask on arrival" | "Poser à l’arrivée";
    ARRIVAL_D = "Otherwise it is only under “Channels & Roles”." | "Sinon, elle n’est que dans « Salons et rôles ».";
    LOOK = "Shown as" | "Présentation";
    LOOK_BUTTONS = "Buttons" | "Boutons";
    LOOK_LIST = "A list" | "Une liste";
    ANSWERS = "Answers" | "Réponses";
    ADD_ANSWER = "Add an answer" | "Ajouter une réponse";
    EDIT_ANSWER = "Edit the answer" | "Modifier la réponse";
    ANSWER_TITLE = "Answer" | "Réponse";
    ANSWER_DESCRIPTION = "Description (optional)" | "Description (facultatif)";
    ANSWER_EMOJI = "Emoji (optional)" | "Émoji (facultatif)";
    GIVES_ROLES = "Roles it gives" | "Rôles qu’elle donne";
    GIVES_CHANNELS = "Channels it adds" | "Salons qu’elle ajoute";
    GIVES_SOMETHING = "An answer gives at least one role or one channel." | "Une réponse donne au moins un rôle ou un salon.";
    NO_QUESTIONS = "No question yet" | "Pas encore de question";
    roles_and_channels(roles, channels) = "Roles: {roles} · Channels: {channels}" | "Rôles : {roles} · Salons : {channels}";
    answers(count) = "Answers: {count}" | "Réponses : {count}";

    // Rules to accept.
    RULES_INTRO = "Newcomers see the server, but can neither write, react nor speak before they accept its rules." | "Les nouveaux voient le serveur, mais ne peuvent ni écrire, ni réagir, ni parler avant d’avoir accepté ses règles.";
    RULES_ON = "Ask to accept the rules" | "Demander d’accepter les règles";
    RULES_ON_D = "Those who are already members are not concerned." | "Les personnes déjà membres ne sont pas concernées.";
    RULES_ABOUT = "What the server is about (optional)" | "De quoi parle le serveur (facultatif)";
    RULES_LIST = "Rules" | "Règles";
    rule(number) = "Rule {number}" | "Règle {number}";
    ADD_RULE = "Add a rule" | "Ajouter une règle";
    NEEDS_RULE = "Write at least one rule first." | "Écrivez d’abord au moins une règle.";
    TERMS_LABEL = "Read and agree to the server rules" | "Lisez et acceptez les règles du serveur";
    OTHER_QUESTIONS = "Other questions" | "Autres questions";
    OTHER_QUESTIONS_D = "With questions, moderators have to agree to each newcomer. Discord only allows them on servers where people apply to join." | "Avec des questions, les modérateurs doivent accepter chaque nouveau. Discord ne les permet que sur les serveurs où l’on demande à entrer.";
    KIND_TEXT = "Short answer" | "Réponse courte";
    KIND_PARAGRAPH = "Paragraph" | "Paragraphe";
    KIND_CHOICE = "Choice" | "Choix";
    KIND_OTHER = "Other" | "Autre";
    CHOICES = "Choices, one per line" | "Choix, un par ligne";

    // Integrations.
    INTEGRATIONS_INTRO = "What is linked to this server, and who linked it." | "Ce qui est relié à ce serveur, et par qui.";
    APPS = "Bots and apps" | "Bots et applications";
    NO_APPS = "No app on this server" | "Aucune application sur ce serveur";
    ACCOUNTS = "Twitch and YouTube" | "Twitch et YouTube";
    SUBSCRIPTIONS = "Role subscriptions" | "Abonnements à des rôles";
    FOLLOWED = "Channels followed" | "Salons suivis";
    follows(source, channel) = "The announcements of {source} arrive in #{channel}" | "Les annonces de {source} arrivent dans #{channel}";
    FOLLOWS_UNKNOWN = "another server" | "un autre serveur";
    SEE_WEBHOOKS = "Manage webhooks" | "Gérer les webhooks";
    added_by(name) = "Added by {name}" | "Ajouté par {name}";
    subscribers(count) = "Subscribers: {count}" | "Abonnés : {count}";
    gives_role(name) = "Gives the role {name}" | "Donne le rôle {name}";
    synced(date) = "Last updated {date}" | "Mis à jour {date}";
    INTEGRATION_OFF = "Disabled" | "Désactivé";
    HAS_BOT = "Bot" | "Bot";
    HAS_COMMANDS = "Commands" | "Commandes";
    COMMAND_ACCESS = "Who can use its commands" | "Qui peut utiliser ses commandes";
    REMOVE = "Remove" | "Retirer";
    remove_title(name) = "Remove {name}?" | "Retirer {name} ?";
    REMOVE_APP_TEXT = "Its bot leaves the server, and its commands and webhooks disappear." | "Son bot quitte le serveur, et ses commandes et webhooks disparaissent.";
    REMOVE_ACCOUNT_TEXT = "Subscribers no longer receive their role." | "Les abonnés ne reçoivent plus leur rôle.";
    REMOVE_FOLLOW_TEXT = "Announcements no longer arrive here. Those already received stay." | "Les annonces n’arrivent plus ici. Celles déjà reçues restent.";

    // Commands of an application.
    BACK_TO_INTEGRATIONS = "All integrations" | "Toutes les intégrations";
    commands_of(name) = "Commands of {name}" | "Commandes de {name}";
    COMMANDS_INTRO = "What is chosen for the app applies to all its commands, except those that have a choice of their own. Administrators can always use them." | "Ce qui est choisi pour l’application vaut pour toutes ses commandes, sauf celles qui ont leur propre choix. Les administrateurs peuvent toujours les utiliser.";
    COMMANDS_LOCKED = "It takes the permissions to manage the server and its roles to change this." | "Il faut pouvoir gérer le serveur et ses rôles pour changer ceci.";
    ALL_COMMANDS = "All commands" | "Toutes les commandes";
    CUSTOMISED = "Customised" | "Personnalisée";
    FOLLOWS_APP = "Like the app" | "Comme l’application";
    EVERYONE = "@everyone" | "@everyone";
    ALL_CHANNELS = "All channels" | "Tous les salons";
    WHO_AND_WHERE = "Who, and where" | "Qui, et où";
    NO_OVERRIDE = "Nothing was changed: everyone allowed to use apps can, or whoever the app chose." | "Rien n’a été changé : qui peut utiliser des applications le peut, ou qui l’application a choisi.";

    // Template.
    TEMPLATE_INTRO = "A template is a copy of this server from which anyone with its link can create another one." | "Un modèle est une copie de ce serveur, à partir de laquelle toute personne ayant son lien peut en créer un autre.";
    TEMPLATE_COPIES = "It has the channels and their topics, the roles and their permissions, and the default settings." | "Il reprend les salons et leurs sujets, les rôles et leurs permissions, ainsi que les réglages par défaut.";
    TEMPLATE_LEAVES = "It has neither messages, members, apps nor the server icon." | "Il ne reprend ni les messages, ni les membres, ni les applications, ni l’icône du serveur.";
    TEMPLATE_NAME = "Template title" | "Titre du modèle";
    TEMPLATE_DESCRIPTION = "Description (optional)" | "Description (facultatif)";
    CREATE_TEMPLATE = "Create the template" | "Créer le modèle";
    TEMPLATE_LINK = "Link of the template" | "Lien du modèle";
    SYNC_TEMPLATE = "Update the copy" | "Mettre la copie à jour";
    DIRTY = "The server has changed since this copy." | "Le serveur a changé depuis cette copie.";
    copied_on(date) = "Server copied {date}" | "Serveur copié {date}";
    DELETE_TEMPLATE = "Delete the template" | "Supprimer le modèle";
    DELETE_TEMPLATE_TITLE = "Delete this template?" | "Supprimer ce modèle ?";
    DELETE_TEMPLATE_TEXT = "Its link stops working. Servers made from it stay as they are." | "Son lien cesse de fonctionner. Les serveurs créés à partir de lui restent tels quels.";
    USE_TEMPLATE = "I have the link of a template" | "J’ai le lien d’un modèle";
    USE_TEMPLATE_TEXT = "Paste the link of a template to create a server like the one it was copied from." | "Collez le lien d’un modèle pour créer un serveur semblable à celui dont il est la copie.";
    TEMPLATE_HINT = "https://discord.new/hgM48av5Q69A" | "https://discord.new/hgM48av5Q69A";
    WRONG_TEMPLATE = "This is not the link of a template." | "Ce n’est pas le lien d’un modèle.";
    TEMPLATE_ELSEWHERE = "You have no account on the server that this template comes from." | "Vous n’avez pas de compte sur le serveur d’où vient ce modèle.";
    template_of(name) = "Template “{name}”" | "Modèle « {name} »";
    made_by(name) = "Made by {name}" | "Créé par {name}";

    // Its own address.
    VANITY = "Custom invitation link" | "Lien d’invitation personnalisé";
    VANITY_D = "An address of your choice, which never expires. At least one text channel must be visible to everyone." | "Une adresse de votre choix, qui n’expire jamais. Au moins un salon textuel doit être visible par tout le monde.";
    VANITY_RULES = "2 to 25 lowercase letters, digits or hyphens." | "2 à 25 lettres minuscules, chiffres ou traits d’union.";
    VANITY_CODE = "End of the address" | "Fin de l’adresse";
    VANITY_NONE = "No address yet." | "Pas encore d’adresse.";
    vanity_locked(level) = "Servers at boost level 3 can choose their own address. This one is at level {level}." | "Les serveurs de niveau de boost 3 peuvent choisir leur adresse. Celui-ci est au niveau {level}.";
    VANITY_TAKEN = "This address is already taken, or cannot be used." | "Cette adresse est déjà prise, ou ne peut pas être utilisée.";
    VANITY_SAVED = "The server has a new address" | "Le serveur a une nouvelle adresse";
    VANITY_GONE = "The address was given up" | "L’adresse a été abandonnée";
    give_up_title(code) = "Give up the address “{code}”?" | "Abandonner l’adresse « {code} » ?";
    GIVE_UP_TEXT = "It stops working, and another server may take it." | "Elle cesse de fonctionner, et un autre serveur pourra la prendre.";
    GIVE_UP = "Give it up" | "L’abandonner";

    // Figures.
    FIGURES_INTRO = "What the server tells about itself." | "Ce que le serveur dit de lui-même.";
    F_MEMBERS = "Members" | "Membres";
    F_ONLINE = "Online" | "En ligne";
    F_BOOSTS = "Boosts" | "Boosts";
    F_CHANNELS = "Channels" | "Salons";
    F_ROLES = "Roles" | "Rôles";
    F_EMOJIS = "Emoji" | "Émojis";
    level(level) = "Level {level}" | "Niveau {level}";
    of_max(max) = "of {max} at most" | "sur {max} au plus";
    share(percent) = "{percent}% of the members" | "{percent} % des membres";
    F_CREATED = "Created on" | "Créé le";
    INSIGHTS = "Growth, activity and arrivals over time" | "Croissance, activité et arrivées au fil du temps";
    INSIGHTS_D = "Discord only shows them on its site, to those with the permission to view them, for servers that are large enough." | "Discord ne les montre que sur son site, à qui a la permission de les voir, pour les serveurs assez grands.";
    OPEN_INSIGHTS = "Open on discord.com" | "Ouvrir sur discord.com";
}
