# À faire

[English](../ROADMAP.md)

Ce qui est décidé et pas encore commencé, dans l'ordre prévu. Ce qui existe déjà est
décrit dans le [README](README.md).

## 1. La voix

**Serveur (`turbocord-server`)**
- [ ] Salons vocaux : entrer, sortir, voir qui est là, déplacer et déconnecter quelqu'un
- [ ] Connexion vocale compatible avec le protocole de Discord : la même application doit
      marcher des deux côtés
- [ ] Relais du son sans le décoder ni le mélanger, pour qu'un petit VPS suffise
- [ ] Appels en message privé et en groupe
- [ ] Permissions : se connecter, parler, couper le micro ou le son des autres, priorité
- [ ] Limites réglables : débit, nombre de personnes par salon et pour tout le serveur
- [ ] Port UDP à ouvrir : Docker, systemd, pare-feu, et le guide d'hébergement

**Application**
- [ ] Rejoindre un salon vocal sur Discord et sur votre serveur, chacun par sa propre
      connexion
- [ ] Choix du micro et de la sortie, touche pour parler, réduction de bruit
- [ ] Chiffrement de bout en bout, là où le serveur le demande
- [ ] Durée de l'appel affichée sous le salon vocal
- [ ] Volume de chaque personne réglable de 0 à 400 %

## 2. La vidéo et le partage d'écran

**Serveur (`turbocord-server`)**
- [ ] Relais de la caméra et du partage d'écran, sans les réencoder
- [ ] N'envoyer à chacun que ce qu'il regarde, dans la qualité que sa connexion supporte
- [ ] Permission « Vidéo », et limites de qualité et de débit réglables

**Application**
- [ ] Caméra, partage d'une fenêtre ou de l'écran, avec le son
- [ ] Décodage par la carte graphique quand elle le permet
- [ ] Une vidéo dans un volet de la vue partagée

## À vérifier avant de commencer

- Ce que le protocole vocal de Discord exige aujourd'hui, notamment son chiffrement de
  bout en bout.
- La mémoire et le réseau utilisés par le relais à 10, 25 et 50 personnes.
