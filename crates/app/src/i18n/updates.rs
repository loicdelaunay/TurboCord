use super::texts;

texts! {
    TITLE = "Updates" | "Mises à jour";
    current(version) = "You have version {version}" | "Vous avez la version {version}";
    MODE = "New versions of TurboCord" | "Nouvelles versions de TurboCord";
    MODE_DETAIL = "Looked for on GitHub when TurboCord starts, then once a day." | "Cherchées sur GitHub au démarrage de TurboCord, puis une fois par jour.";
    AUTOMATIC = "Automatic" | "Automatique";
    NOTIFY = "Only tell me" | "Me prévenir";
    OFF = "Off" | "Désactivées";
    EXTENSIONS = "Update extensions too" | "Mettre aussi à jour les extensions";
    EXTENSIONS_DETAIL = "Those that ask for new permissions always wait for your agreement." | "Celles qui demandent de nouvelles permissions attendent toujours votre accord.";
    CHECK_NOW = "Check now" | "Vérifier maintenant";
    CHECKING = "Checking…" | "Vérification…";
    NOT_CHECKED = "Not checked since TurboCord started." | "Pas encore vérifié depuis le démarrage de TurboCord.";
    UP_TO_DATE = "TurboCord is up to date." | "TurboCord est à jour.";
    NO_KEY = "This build has no signing key: it cannot tell whether an update really comes from the project, so it never looks for any. Download new versions from the project’s page." | "Cette version n’a pas de clé de signature : elle ne peut pas savoir si une mise à jour vient vraiment du projet, et n’en cherche donc jamais. Téléchargez les nouvelles versions depuis la page du projet.";
    FAILED = "The check failed. TurboCord will try again later." | "La vérification a échoué. TurboCord réessaiera plus tard.";
    available(version, size) = "Version {version} is available ({size})" | "La version {version} est disponible ({size})";
    downloading(version, percent) = "Downloading version {version}: {percent}%" | "Téléchargement de la version {version} : {percent} %";
    ready(version) = "Version {version} is ready" | "La version {version} est prête";
    READY_DETAIL = "It is installed the next time TurboCord starts." | "Elle s’installe au prochain démarrage de TurboCord.";
    READY_CALL = "Restarting would end your call: it can wait until you hang up." | "Redémarrer mettrait fin à votre appel : cela peut attendre que vous raccrochiez.";
    DOWNLOAD = "Download" | "Télécharger";
    RESTART = "Restart to update" | "Redémarrer pour mettre à jour";
    manual(version) = "Version {version} is available, but has to be installed by hand" | "La version {version} est disponible, mais doit être installée à la main";
    MANUAL_PACKAGE = "TurboCord was installed by your system, which also updates it." | "TurboCord a été installé par votre système, qui le met aussi à jour.";
    MANUAL_PLACE = "TurboCord cannot replace itself where it is." | "TurboCord ne peut pas se remplacer là où il est.";
    MANUAL_NO_FILE = "This version has no file for your system." | "Cette version n’a pas de fichier pour votre système.";
    MANUAL_TOO_OLD = "Yours is too old to update by itself." | "La vôtre est trop ancienne pour se mettre à jour seule.";
    OPEN_PAGE = "Open the page" | "Ouvrir la page";
    rejected(version) = "Version {version} did not start on this computer: the previous one was put back." | "La version {version} n’a pas démarré sur cet ordinateur : la précédente a été remise.";
    NOTES = "What is new" | "Nouveautés";
}
