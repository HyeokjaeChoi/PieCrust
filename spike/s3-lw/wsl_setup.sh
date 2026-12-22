#!/bin/bash
# As root inside the distribution: an ordinary user, node from nodejs.org checked against its published hash.
set -e
useradd -m -s /bin/bash dev; echo 'dev ALL=(ALL) NOPASSWD:ALL' > /etc/sudoers.d/dev
cp -r "$1" /home/dev/s3-lw; sed -i 's/\r$//' /home/dev/s3-lw/*; chmod +x /home/dev/s3-lw/*.sh; chown -R dev: /home/dev/s3-lw
apt-get update -qq; apt-get install -y -qq --no-install-recommends build-essential strace curl xz-utils > /dev/null
V=v24.24.0; F=node-$V-linux-x64.tar.xz; cd /tmp; curl -fsSLO https://nodejs.org/dist/$V/$F; curl -fsSL https://nodejs.org/dist/$V/SHASUMS256.txt | grep " $F\$" | sha256sum -c -
mkdir /opt/node; tar xJf $F -C /opt/node --strip-components 1; ln -s /opt/node/bin/node /opt/node/bin/npm /usr/local/bin/
echo "init: $(ps -p 1 -o comm=), wsl.conf: $(tr '\n' ' ' < /etc/wsl.conf 2>/dev/null)"
