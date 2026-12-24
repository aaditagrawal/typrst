BLOOD ?= blood
BLOOD_FLAGS ?= --release --opt 2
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

.PHONY: all build optimized optimized-static bootstrap bootstrap-newcm bootstrap-emoji bootstrap-cjk check test unit integration sanitize compare compat bench rust
all: build
build:
	$(BLOOD) build $(BLOOD_FLAGS) -o ./typrst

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

check:
	$(BLOOD) check
	$(BLOOD) lint

test: unit integration

unit:
	$(BLOOD) test --release

integration: build
	$(PYTHON) -m unittest discover -s scripts -p "test_*.py"

sanitize:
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
