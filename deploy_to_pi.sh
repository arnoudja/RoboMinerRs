#!/usr/bin/env bash
# Cross-build the arm64 .deb, then install that one file on robopi.
# Ansible only copies and installs; it does not run the cross toolchain.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "${ROOT}"

if ! command -v ansible-playbook >/dev/null 2>&1; then
    echo "Required command not found: ansible-playbook" >&2
    echo "Install ansible or ansible-core on this build machine." >&2
    exit 1
fi

echo "### Building the package ###"
resources/scripts/build-deb.sh

deb_dir="${ROOT}/target/aarch64-unknown-linux-gnu/debian"
if [[ ! -d "${deb_dir}" ]]; then
    echo "No arm64 package directory: ${deb_dir}" >&2
    echo "resources/scripts/build-deb.sh did not produce a Raspberry Pi .deb." >&2
    exit 1
fi

# Newest file only. head can SIGPIPE sort; || true keeps pipefail from hiding a hit.
deb="$(
    find "${deb_dir}" -maxdepth 1 -type f -name 'robominer_*_arm64.deb' -printf '%T@ %p\n' \
        | sort -nr \
        | head -n 1 \
        | cut -d' ' -f2- || true
)"

if [[ -z "${deb}" || ! -f "${deb}" ]]; then
    echo "No robominer_*_arm64.deb found under ${deb_dir}" >&2
    exit 1
fi

echo "### Deploying ${deb} to robopi ###"
ansible-playbook \
    -i deploy/ansible/inventory.ini \
    deploy/ansible/deploy-pi.yml \
    -e "deb_path=${deb}"

echo "### Done ###"
