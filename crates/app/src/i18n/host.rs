//! How to run one's own server.

use super::texts;

texts! {
    TITLE = "Host your own server" | "Héberger votre propre serveur";
    INTRO = "turbocord-server is a private place for you and your friends: one small program on a machine you rent, whose messages stay there." | "turbocord-server est un endroit privé pour vous et vos amis : un petit programme sur une machine que vous louez, où restent vos messages.";
    STEP_1 = "Rent a VPS and a domain name" | "Louez un VPS et un nom de domaine";
    STEP_1_D = "The smallest one is enough: 1 vCPU and 512 MB of memory, on Linux. Point a name such as chat.example.org to its address." | "Le plus petit suffit : 1 vCPU et 512 Mo de mémoire, sous Linux. Faites pointer un nom comme chat.exemple.fr vers son adresse.";
    STEP_2 = "Install the server" | "Installez le serveur";
    STEP_2_D = "With Docker, on that machine. HTTPS is automatic." | "Avec Docker, sur cette machine. Le HTTPS est automatique.";
    STEP_3 = "Connect to it" | "Connectez-vous";
    STEP_3_D = "The second command showed your password and an invitation. Add the address of the server here and log in." | "La dernière commande avant le démarrage a affiché votre mot de passe et une invitation. Ajoutez ici l’adresse du serveur et connectez-vous.";
    STEP_4 = "Create your space and invite" | "Créez votre espace et invitez";
    STEP_4_D = "Create a server in the app, then send its link. As an administrator, you can let that link create accounts too." | "Créez un serveur dans l’application, puis envoyez son lien. En tant qu’administrateur, vous pouvez aussi permettre à ce lien de créer des comptes.";
    GUIDE = "Read the full guide" | "Lire le guide complet";
    CONNECT = "Connect to my server" | "Me connecter à mon serveur";
    COPY_COMMANDS = "Copy the commands" | "Copier les commandes";
    ADD_HOST = "Host your own" | "Héberger le vôtre";
    ADD_HOST_D = "A private server on your own machine: how to do it, step by step." | "Un serveur privé sur votre propre machine : comment faire, pas à pas.";
}
