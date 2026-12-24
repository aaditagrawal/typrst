# Source this file at the root of the checkout after 'make bootstrap'.
export PATH="$PWD/.tools/blood/bin:$PWD/.tools/typst-0.15.1:$PATH"
if [ -z "${TYPRST_NEWCM_DIR+x}" ] && [ -d "$PWD/.tools/typst-assets-0.15.1/files/fonts" ]; then
    export TYPRST_NEWCM_DIR="$PWD/.tools/typst-assets-0.15.1/files/fonts"
fi
