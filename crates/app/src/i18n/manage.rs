//! Settings of guilds and channels.

use super::texts;

texts! {
    UNSAVED = "Careful — you have unsaved changes!" | "Attention, certaines modifications ne sont pas enregistrées !";
    RESET = "Reset" | "Réinitialiser";
    SEARCH = "Search" | "Rechercher";
    NOTHING_FOUND = "Nothing found" | "Aucun résultat";
    FACTOR_TEXT = "Prove that it is you before going on." | "Prouvez que c’est bien vous avant de continuer.";
    NO_CHOOSER = "No file chooser is available here. Drop a picture on the field instead." | "Aucun sélecteur de fichiers n’est disponible ici. Déposez plutôt une image sur le champ.";
    BAD_PICTURE = "This picture cannot be read. Use a PNG, JPEG, GIF or WebP file." | "Cette image est illisible. Utilisez un fichier PNG, JPEG, GIF ou WebP.";
    PICTURE_TOO_BIG = "This file is too large." | "Ce fichier est trop volumineux.";
    ANIMATION_TOO_BIG = "This animated picture is too large for this use." | "Cette image animée est trop volumineuse pour cet usage.";
    NONE = "None" | "Aucun";
    ADD = "Add" | "Ajouter";
    CREATE = "Create" | "Créer";
    REMOVE = "Remove" | "Retirer";
    DONE = "Done" | "Terminé";
    NEVER = "Never" | "Jamais";
    LOAD_MORE = "Load more" | "Afficher la suite";

    // Guild: overview.
    OVERVIEW = "Overview" | "Vue d’ensemble";
    ICON = "Server icon" | "Icône du serveur";
    CHANGE_ICON = "Change the icon" | "Changer l’icône";
    BANNER = "Banner" | "Bannière";
    CHANGE_BANNER = "Change the banner" | "Changer la bannière";
    ICON_HINT = "A square picture of 512 × 512 pixels or more looks best. You can also drop a file." | "Une image carrée d’au moins 512 × 512 pixels rendra le mieux. Vous pouvez aussi déposer un fichier.";
    NAME = "Server name" | "Nom du serveur";
    DESCRIPTION = "Description" | "Description";
    DESCRIPTION_HINT = "Shown on invitations and in the directory." | "Affichée sur les invitations et dans l’annuaire.";
    SYSTEM_CHANNEL = "System messages channel" | "Salon des messages système";
    SYSTEM_CHANNEL_D = "Where arrivals are announced." | "Là où les arrivées sont annoncées.";
    NO_SYSTEM = "No system messages" | "Pas de messages système";
    DEFAULT_NOTIFICATIONS = "Default notification settings" | "Notifications par défaut";
    DEFAULT_NOTIFICATIONS_D = "For members who did not choose. “Only @mentions” is kinder in a busy server." | "Pour les membres qui n’ont rien choisi. « @mentions seulement » est plus reposant dans un serveur actif.";
    ALL_MESSAGES = "All messages" | "Tous les messages";
    ONLY_MENTIONS = "Only @mentions" | "@mentions seulement";
    LISTED = "Show in the directory" | "Afficher dans l’annuaire";
    LISTED_D = "Anyone with an account on this server can find it in Discover and join without an invitation." | "Toute personne ayant un compte sur ce serveur peut le trouver dans Découvrir et le rejoindre sans invitation.";
    OWNER = "Owner" | "Propriétaire";
    TRANSFER = "Transfer ownership" | "Transférer la propriété";
    TRANSFER_D = "Gives the whole server to another member. Only they can give it back." | "Donne tout le serveur à un autre membre, qui seul pourra vous le rendre.";
    transfer_title(name) = "Give this server to {name}?" | "Donner ce serveur à {name} ?";
    TRANSFER_TEXT = "They become the owner at once. You keep your roles, but only they can delete the server or give it back." | "Cette personne en devient aussitôt propriétaire. Vous gardez vos rôles, mais elle seule pourra supprimer le serveur ou vous le rendre.";
    TRANSFERRED = "The server has a new owner" | "Le serveur a un nouveau propriétaire";

    // Sections and pages.
    EXPRESSIONS = "Expressions" | "Expressions";
    EMOJIS = "Emoji" | "Émojis";
    STICKERS = "Stickers" | "Autocollants";
    PEOPLE = "People" | "Personnes";
    MEMBERS = "Members" | "Membres";
    ROLES = "Roles" | "Rôles";
    INVITES = "Invitations" | "Invitations";
    APPS = "Apps" | "Applications";
    WEBHOOKS = "Webhooks" | "Webhooks";
    MODERATION = "Moderation" | "Modération";
    SAFETY = "Safety setup" | "Sécurité";
    AUDIT = "Audit log" | "Journal d’audit";
    BANS = "Bans" | "Bannissements";
    DELETE_GUILD = "Delete server" | "Supprimer le serveur";
    delete_guild_text(name) = "Channels, messages and files of {name} are deleted for everyone. This cannot be undone. Type its name to confirm." | "Les salons, messages et fichiers de {name} sont supprimés pour tout le monde. C’est définitif. Saisissez son nom pour confirmer.";
    GUILD_DELETED = "The server was deleted" | "Le serveur a été supprimé";

    // Roles.
    ROLES_INTRO = "Use roles to group members and give them permissions. Drag them to change their order: a member has the colour of their highest role, and can only manage those below it." | "Les rôles servent à regrouper les membres et à leur donner des permissions. Faites-les glisser pour changer leur ordre : un membre a la couleur de son rôle le plus élevé, et ne gère que ceux qui sont en dessous.";
    CREATE_ROLE = "Create role" | "Créer un rôle";
    NEW_ROLE = "new role" | "nouveau rôle";
    EVERYONE_ROLE = "Default permissions" | "Permissions par défaut";
    EVERYONE_ROLE_D = "@everyone — applies to all members" | "@everyone — s’applique à tous les membres";
    SEARCH_ROLES = "Search roles" | "Rechercher un rôle";
    BACK_TO_ROLES = "All roles" | "Tous les rôles";
    ROLE_DISPLAY = "Display" | "Affichage";
    ROLE_PERMISSIONS = "Permissions" | "Permissions";
    role_members(count) = "Members ({count})" | "Membres ({count})";
    ROLE_NAME = "Role name" | "Nom du rôle";
    ROLE_COLOR = "Role colour" | "Couleur du rôle";
    ROLE_COLOR_D = "Members take the colour of their highest role that has one." | "Les membres prennent la couleur du plus élevé de leurs rôles qui en a une.";
    CUSTOM_COLOR = "Hexadecimal code" | "Code hexadécimal";
    ROLE_ICON = "Role icon" | "Icône du rôle";
    ROLE_ICON_D = "Shown next to the names of members, at a small size." | "Affichée à côté du nom des membres, en petit.";
    CHOOSE_PICTURE = "Choose a picture" | "Choisir une image";
    CHOOSE_EMOJI = "Choose an emoji" | "Choisir un émoji";
    HOIST = "Display role members separately from online members" | "Afficher les membres ayant ce rôle séparément";
    MENTIONABLE = "Allow anyone to @mention this role" | "Permettre à tout le monde de @mentionner ce rôle";
    MENTIONABLE_D = "Those allowed to mention everyone always can." | "Qui peut mentionner tout le monde le peut toujours.";
    CLEAR_PERMISSIONS = "Clear permissions" | "Effacer les permissions";
    SEARCH_PERMISSIONS = "Search permissions" | "Rechercher une permission";
    ADD_MEMBERS = "Add members" | "Ajouter des membres";
    NO_ROLE_MEMBERS = "Nobody has this role yet." | "Personne n’a encore ce rôle.";
    REMOVE_FROM_ROLE = "Remove this role" | "Retirer ce rôle";
    MANAGED_ROLE = "This role belongs to an app: the server manages it." | "Ce rôle appartient à une application : le serveur s’en occupe.";
    ROLE_LOCKED = "You can only manage roles below your highest one." | "Vous ne pouvez gérer que les rôles situés sous votre rôle le plus élevé.";
    DELETE_ROLE = "Delete role" | "Supprimer le rôle";
    DELETE_ROLE_TEXT = "Members lose it with its permissions. This cannot be undone." | "Les membres le perdent, avec ses permissions. C’est définitif.";
    COPY_ROLE_ID = "Copy role ID" | "Copier l’identifiant du rôle";
    EDIT_ROLE = "Edit role" | "Modifier le rôle";

    // Emojis and stickers.
    EMOJI_INTRO = "Add emojis that anyone here can use. Names have 2 to 32 letters, digits or underscores; pictures are made smaller when needed." | "Ajoutez des émojis que tout le monde ici peut utiliser. Les noms ont de 2 à 32 lettres, chiffres ou tirets bas ; les images sont réduites au besoin.";
    UPLOAD_EMOJI = "Upload emoji" | "Ajouter des émojis";
    emojis_used(kind, count, max) = "{kind} — {count} of {max}" | "{kind} — {count} sur {max}";
    STATIC_EMOJI = "Emoji" | "Émojis";
    ANIMATED_EMOJI = "Animated emoji" | "Émojis animés";
    NO_EMOJI = "No emoji yet" | "Pas encore d’émoji";
    DELETE_EMOJI_TEXT = "Messages where it was used will show its name." | "Les messages où il était utilisé afficheront son nom.";
    RENAME = "Rename" | "Renommer";
    EMOJI_NAME = "Name" | "Nom";
    STICKER_INTRO = "Add stickers that anyone here can send: PNG pictures, or animated ones of 320 × 320 pixels and 512 KB at most." | "Ajoutez des autocollants que tout le monde ici peut envoyer : images PNG, ou animées de 320 × 320 pixels et 512 Ko au plus.";
    UPLOAD_STICKER = "Upload sticker" | "Ajouter un autocollant";
    EDIT_STICKER = "Edit sticker" | "Modifier l’autocollant";
    STICKER_NAME = "Sticker name" | "Nom de l’autocollant";
    STICKER_EMOJI = "Related emoji" | "Émoji associé";
    STICKER_EMOJI_D = "The sticker is suggested for this emoji." | "L’autocollant est proposé pour cet émoji.";
    STICKER_DESCRIPTION = "Description, for screen readers" | "Description, pour les lecteurs d’écran";
    NO_STICKER = "No sticker yet" | "Pas encore d’autocollant";
    DELETE_STICKER_TEXT = "Messages where it was sent keep it only by name." | "Les messages où il a été envoyé n’en gardent que le nom.";

    // Invitations.
    INVITES_INTRO = "The active invitations. Whoever has one of these links can join." | "Les invitations actives. Qui possède l’un de ces liens peut rejoindre.";
    CHANNEL_INVITES_INTRO = "The active invitations to this channel." | "Les invitations actives vers ce salon.";
    CREATE_INVITE = "Create invitation" | "Créer une invitation";
    NO_INVITES = "No invitation yet" | "Pas encore d’invitation";
    NO_INVITES_D = "Create one to share a link with your friends." | "Créez-en une pour partager un lien avec vos amis.";
    uses(count) = "Uses: {count}" | "Utilisations : {count}";
    uses_of(count, max) = "Uses: {count} of {max}" | "Utilisations : {count} sur {max}";
    expires(date) = "Expires {date}" | "Expire {date}";
    NEVER_EXPIRES = "Never expires" | "N’expire jamais";
    EXPIRED = "Expired" | "Expirée";
    REVOKE = "Revoke" | "Révoquer";
    REVOKE_TITLE = "Revoke this invitation?" | "Révoquer cette invitation ?";
    REVOKE_TEXT = "The link stops working. Those who already joined stay." | "Le lien cesse de fonctionner. Les personnes déjà arrivées restent.";

    // Members.
    SEARCH_MEMBERS = "Search by name or identifier" | "Rechercher par nom ou identifiant";
    SORT = "Sort" | "Trier";
    SORT_JOINED_NEW = "Joined last" | "Arrivés en dernier";
    SORT_JOINED_OLD = "Joined first" | "Arrivés en premier";
    SORT_ACCOUNT_NEW = "Newest accounts" | "Comptes les plus récents";
    SORT_ACCOUNT_OLD = "Oldest accounts" | "Comptes les plus anciens";
    ALL_ROLES = "All roles" | "Tous les rôles";
    joined(date) = "Joined {date}" | "A rejoint le {date}";
    selected(count) = "Selected: {count}" | "Sélection : {count}";
    UNSELECT = "Clear the selection" | "Annuler la sélection";
    ADD_ROLE = "Add a role" | "Ajouter un rôle";
    TIMED_OUT = "Timed out" | "Exclu temporairement";
    NO_MEMBERS = "Nobody matches" | "Personne ne correspond";

    // Bans.
    BANS_INTRO = "Banned people cannot come back, whatever invitation they have. Removing the ban lets them return." | "Les personnes bannies ne peuvent pas revenir, quelle que soit leur invitation. Lever le bannissement le leur permet.";
    SEARCH_BANS = "Search bans by name or identifier" | "Rechercher par nom ou identifiant";
    NO_BANS = "Nobody is banned" | "Personne n’est banni";
    NO_BANS_D = "Hopefully it stays that way." | "Espérons que cela dure.";
    NO_REASON = "No reason given" | "Aucune raison donnée";
    UNBAN = "Remove ban" | "Lever le bannissement";
    unban_title(name) = "Remove the ban of {name}?" | "Lever le bannissement de {name} ?";
    UNBAN_TEXT = "They can come back with an invitation." | "Cette personne pourra revenir avec une invitation.";

    // Webhooks.
    WEBHOOKS_INTRO = "A webhook is an address through which a program writes in a channel. Whoever knows it can write there: keep it secret." | "Un webhook est une adresse par laquelle un programme écrit dans un salon. Qui la connaît peut y écrire : gardez-la secrète.";
    NEW_WEBHOOK = "New webhook" | "Nouveau webhook";
    WEBHOOK_NAME = "Name" | "Nom";
    WEBHOOK_CHANNEL = "Channel" | "Salon";
    COPY_WEBHOOK = "Copy webhook URL" | "Copier l’URL du webhook";
    NO_WEBHOOKS = "No webhook yet" | "Pas encore de webhook";
    created_by(name, date) = "Created by {name} on {date}" | "Créé par {name} le {date}";
    created_on(date) = "Created on {date}" | "Créé le {date}";
    DELETE_WEBHOOK = "Delete webhook" | "Supprimer le webhook";
    DELETE_WEBHOOK_TEXT = "Programs using its address can no longer write here." | "Les programmes qui utilisent son adresse ne pourront plus écrire ici.";
    FOLLOWED_CHANNEL = "Follows a channel" | "Suit un salon";
    APP_WEBHOOK = "Belongs to an app" | "Appartient à une application";

    // Moderation.
    VERIFICATION = "Verification level" | "Niveau de vérification";
    VERIFICATION_D = "Members must meet it before they can write. Those who have a role are not concerned." | "Les membres doivent y répondre avant de pouvoir écrire. Ceux qui ont un rôle ne sont pas concernés.";
    LEVEL_0 = "None" | "Aucun";
    LEVEL_0_D = "Unrestricted" | "Sans restriction";
    LEVEL_1 = "Low" | "Faible";
    LEVEL_1_D = "Must have a verified e-mail address" | "Adresse e-mail vérifiée obligatoire";
    LEVEL_2 = "Medium" | "Moyen";
    LEVEL_2_D = "Must be registered for more than 5 minutes" | "Compte créé depuis plus de 5 minutes";
    LEVEL_3 = "High" | "Élevé";
    LEVEL_3_D = "Must be a member of this server for more than 10 minutes" | "Membre du serveur depuis plus de 10 minutes";
    LEVEL_4 = "Highest" | "Maximum";
    LEVEL_4_D = "Must have a verified phone number" | "Numéro de téléphone vérifié obligatoire";
    FILTER = "Explicit image filter" | "Filtre d’images explicites";
    FILTER_D = "Whose pictures the server looks at." | "De qui le serveur analyse les images.";
    FILTER_0 = "Do not filter" | "Ne pas filtrer";
    FILTER_1 = "Filter members without roles" | "Filtrer les membres sans rôle";
    FILTER_2 = "Filter everyone" | "Filtrer tout le monde";

    // Audit log.
    BY_PERSON = "Filter by person" | "Filtrer par personne";
    BY_ACTION = "Filter by action" | "Filtrer par action";
    ALL_PEOPLE = "All people" | "Tout le monde";
    ALL_ACTIONS = "All actions" | "Toutes les actions";
    NO_ENTRIES = "No activity to show" | "Aucune activité à afficher";
    NO_ENTRIES_D = "Actions of moderators appear here." | "Les actions des modérateurs apparaissent ici.";

    // Channel.
    CHANNEL_NAME = "Channel name" | "Nom du salon";
    CATEGORY_NAME = "Category name" | "Nom de la catégorie";
    TOPIC = "Channel topic" | "Sujet du salon";
    GUIDELINES = "Post guidelines" | "Consignes pour les posts";
    SLOW_MODE = "Slow mode" | "Mode lent";
    SLOW_MODE_D = "Members can send one message per interval, unless they manage messages or the channel." | "Chaque membre peut envoyer un message par intervalle, sauf s’il gère les messages ou le salon.";
    THREAD_SLOW_MODE = "Slow mode in new posts" | "Mode lent des nouveaux posts";
    THREAD_SLOW_MODE_THREADS = "Slow mode in new threads" | "Mode lent des nouveaux fils";
    OFF = "Off" | "Désactivé";
    AGE_RESTRICTED = "Age-restricted channel" | "Salon soumis à une limite d’âge";
    AGE_RESTRICTED_D = "Members have to confirm that they are of legal age." | "Les membres doivent confirmer qu’ils ont l’âge légal.";
    AUTO_ARCHIVE = "Hide threads after inactivity" | "Masquer les fils après inactivité";
    AUTO_ARCHIVE_POSTS = "Hide posts after inactivity" | "Masquer les posts après inactivité";
    AUTO_ARCHIVE_D = "New ones leave the channel list after this long without a message." | "Les nouveaux quittent la liste des salons après cette durée sans message.";
    TAGS = "Tags" | "Tags";
    TAGS_D = "Members choose them for their posts, and find posts with them." | "Les membres les choisissent pour leurs posts, et retrouvent des posts grâce à eux.";
    ADD_TAG = "Add tag" | "Ajouter un tag";
    EDIT_TAG = "Edit tag" | "Modifier le tag";
    TAG_NAME = "Tag name" | "Nom du tag";
    TAG_EMOJI = "Emoji (optional)" | "Émoji (facultatif)";
    TAG_MODERATED = "Only moderators can use it" | "Seuls les modérateurs peuvent l’utiliser";
    REQUIRE_TAG = "Require a tag on posts" | "Exiger un tag sur les posts";
    DEFAULT_REACTION = "Default reaction" | "Réaction par défaut";
    DEFAULT_REACTION_D = "Offered in one click on each post." | "Proposée en un clic sur chaque post.";
    SORT_ORDER = "Default sort order" | "Tri par défaut";
    SORT_ACTIVITY = "Recent activity" | "Activité récente";
    SORT_CREATION = "Date posted" | "Date de publication";
    LAYOUT = "Default layout" | "Présentation par défaut";
    LAYOUT_LIST = "List" | "Liste";
    LAYOUT_GALLERY = "Gallery" | "Galerie";

    // Channel permissions.
    PERMISSIONS = "Permissions" | "Permissions";
    PERMISSIONS_INTRO = "Choose who can access this channel, and what they can do there." | "Choisissez qui a accès à ce salon, et ce que chacun peut y faire.";
    synced(name) = "Permissions synced with the category {name}" | "Permissions synchronisées avec la catégorie {name}";
    not_synced(name) = "Permissions not synced with the category {name}" | "Permissions non synchronisées avec la catégorie {name}";
    SYNC = "Sync now" | "Synchroniser";
    SYNC_TEXT = "The permissions of this channel are replaced with those of its category." | "Les permissions de ce salon sont remplacées par celles de sa catégorie.";
    PRIVATE_CHANNEL = "Private channel" | "Salon privé";
    PRIVATE_CATEGORY = "Private category" | "Catégorie privée";
    PRIVATE_CHANNEL_D = "Only the roles and members you choose, and administrators, can see it." | "Seuls les rôles et membres choisis, ainsi que les administrateurs, peuvent le voir.";
    PRIVATE_CATEGORY_D = "Only the roles and members you choose, and administrators, can see it. Its synced channels follow." | "Seuls les rôles et membres choisis, ainsi que les administrateurs, peuvent la voir. Ses salons synchronisés suivent.";
    WHO_HAS_ACCESS = "Who can access this channel?" | "Qui a accès à ce salon ?";
    ADD_ACCESS = "Add members or roles" | "Ajouter des membres ou des rôles";
    ADD_ROLE_ACCESS = "Add a role" | "Ajouter un rôle";
    ADD_MEMBER_ACCESS = "Add a member" | "Ajouter un membre";
    ALWAYS_ACCESS = "Always has access" | "A toujours accès";
    ADVANCED_PERMISSIONS = "Advanced permissions" | "Permissions avancées";
    ROLES_AND_MEMBERS = "Roles and members" | "Rôles et membres";
    DENY = "Deny" | "Refuser";
    INHERIT = "Same as the server" | "Comme le serveur";
    ALLOW = "Allow" | "Autoriser";
    remove_overwrite_title(name) = "Remove {name}?" | "Retirer {name} ?";
    REMOVE_OVERWRITE_TEXT = "What was allowed or denied here for them no longer applies." | "Ce qui était autorisé ou refusé ici ne s’applique plus.";
    LOSES_ACCESS_TITLE = "Lose access to this channel?" | "Perdre l’accès à ce salon ?";
    LOSES_ACCESS_TEXT = "With this change, you can no longer see this channel yourself." | "Avec ce changement, vous ne verrez plus vous-même ce salon.";
    DELETE_CHANNEL = "Delete channel" | "Supprimer le salon";
    DELETE_CATEGORY = "Delete category" | "Supprimer la catégorie";
}
