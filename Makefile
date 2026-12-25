# The path itself: old versions of make look commands up in the PATH they were started with.
BLOOD ?= $(if $(wildcard .tools/blood/bin/blood),$(CURDIR)/.tools/blood/bin/blood,blood)
BLOOD_FLAGS ?= --release --opt 2 --lto thin
PYTHON ?= python3
TYPST ?= typst
export PATH := $(CURDIR)/.tools/blood/bin:$(CURDIR)/.tools/typst-0.15.1:$(PATH)
export TYPRST_TYPST := $(TYPST)
export TYPRST_BIN := $(CURDIR)/typrst
NEWCM := $(CURDIR)/.tools/typst-assets-0.15.1/files/fonts
ifneq ($(wildcard .tools/typst-assets-0.15.1/files/fonts/NewCM10-Regular.otf),)
export TYPRST_NEWCM_DIR ?= $(NEWCM)
export TYPRST_TEST_NEWCM_DIR ?= $(NEWCM)
endif

# Optional machine-local overrides, e.g. a nonstandard Clang path.
-include .tools/local.mk

.PHONY: all packages build dev conform conform-setup corpus optimized optimized-static bootstrap bootstrap-newcm bootstrap-emoji bootstrap-cjk check lint test unit integration sanitize compare compat bench rust
all: build

# Blood's own image and TLS packages, pinned in package.lock. Needs the network once.
packages:
	@$(BLOOD) pkg fetch --offline > /dev/null 2>&1 || $(BLOOD) pkg fetch

build: packages
	$(BLOOD) build $(BLOOD_FLAGS) -o ./typrst

# A quick unoptimized build
dev: packages
	$(BLOOD) build --dev -o ./typrst

# Compare with the official crates: Typst's own test suite, its exported files, and documents and templates from the web
conform-setup: packages
	scripts/conform/setup.sh
	$(BLOOD) build typrstdev.main --release -o .tools/typrst-dev

conform: conform-setup
	$(PYTHON) -I scripts/conform/suite.py .tools/typrst-dev --list-failures
	$(PYTHON) -I scripts/conform/export.py .tools/typrst-dev

corpus: conform-setup
	$(PYTHON) -I scripts/conform/corpus.py --fetch
	$(PYTHON) -I scripts/conform/corpus.py .tools/typrst-dev --list-failures

optimized:
	$(PYTHON) scripts/optimize.py --blood "$(BLOOD)"

optimized-static:
	$(PYTHON) scripts/optimize.py --blood "$(BLOOD)" --static-pie -o ./typrst-pgo-static

bootstrap:
	$(PYTHON) scripts/bootstrap.py

bootstrap-newcm:
	$(PYTHON) scripts/bootstrap.py --newcm

bootstrap-emoji:
	$(PYTHON) scripts/bootstrap.py --emoji

bootstrap-cjk:
	$(PYTHON) scripts/bootstrap.py --cjk

check: packages
	$(BLOOD) check

# Style advice. Fails while there are warnings; the ported libraries still have many about catches that drop the error.
lint: packages
	$(BLOOD) lint

test: unit integration

# One package after the other. The compiler can need more than 8 GB of memory for one.
UNITS := typrst ty $(filter-out uni hayro,$(notdir $(wildcard lib/*))) raster.kurbo raster.codec uni.segment_tests uni.uni_tests
unit: packages
	@for unit in $(UNITS); do echo "$$unit"; $(BLOOD) test $$unit || exit 1; done

integration: build
	$(PYTHON) -m unittest discover -s scripts -p "test_*.py"

sanitize: packages
	$(BLOOD) test --asan

compare: build
	$(PYTHON) scripts/compare_layout.py --generated --pixels --typst "$(TYPST)"

compat: build
	@test -n "$(SUITE)" && test -d "$(SUITE)" || { echo 'Set SUITE to a Typst tests/suite checkout' >&2; exit 2; }
	$(PYTHON) scripts/compat.py "$(SUITE)" --typst "$(TYPST)"

bench: build
	$(PYTHON) scripts/hillclimb.py --generated --typst "$(TYPST)"

rust:
	cargo build --release
