# To run a single test: `make test/argument-parsing.test`
# To run all tests: `make test`

MAKEFLAGS += -k # keep running on failure
MAKEFLAGS += -j1 # explicitly run on a single thread

SHELL := /bin/sh

all_tests := $(basename $(wildcard test/*.test.sh))
forgejo_tests := $(filter test/forgejo%,$(all_tests))
non_forgejo_tests := $(filter-out test/forgejo%,$(all_tests))

# Time limit for each test file in CI, such as `timeout 10m`. Ctrl+C does not
# reach a test with a limit. Empty: no limit
test_limit :=

.PHONY: lint format format-check test test-forgejo test-non-forgejo $(all_tests) rust-crates lint-rust format-check-rust test-rust clean

# Prints the shell files, one on each line: the tracked files with a shell
# extension, and the ones whose first line runs sh, bash, dash or ksh. Symlinks
# are skipped; their tracked targets are listed. Fails outside a Git work tree.
shell_files = tracked=$$(git -c core.quotePath=false ls-files) && \
	printf '%s\n' "$$tracked" | while IFS= read -r f; do \
		[ -f "$$f" ] && [ ! -L "$$f" ] || continue; \
		case $$f in \
		*.sh | *.bash | *.ksh | *.bashrc | *.bash_profile | *.bash_login | \
		*.bash_logout) ;; \
		*) head -n 1 "$$f" | \
			grep -qE '^\#!.*[/ ](sh|bash|dash|ksh)([[:space:]]|$$)' || continue ;; \
		esac; \
		printf '%s\n' "$$f"; \
	done

# Runs the command that follows it on the shell files. Stops when git fails or
# lists no shell file, so that a check never passes on an empty list.
on_shell_files = files=$$($(shell_files)) && [ -n "$$files" ] || \
		{ echo 'No shell files listed' >&2; exit 1; }; \
	printf '%s\n' "$$files" | tr '\n' '\0' | xargs -0

lint:
	@$(on_shell_files) shellcheck --
	@echo "Success, all lints passed."

# The format targets name the files, so they need --apply-ignore to skip the
# files that an ignore section of .editorconfig names
format:
	@$(on_shell_files) shfmt -w --apply-ignore --

format-check:
	@$(on_shell_files) shfmt -d --apply-ignore --
	@echo "Success, all shell files are formatted."

test: $(all_tests)
	@[ -n "$(all_tests)" ] || { echo 'No tests listed' >&2; exit 1; }
	@echo "Success, all tests passed."

test-forgejo: $(forgejo_tests)
	@[ -n "$(forgejo_tests)" ] || { echo 'No Forgejo tests listed' >&2; exit 1; }
	@echo "Success, all Forgejo tests passed."

test-non-forgejo: $(non_forgejo_tests)
	@[ -n "$(non_forgejo_tests)" ] || { echo 'No non-Forgejo tests listed' >&2; exit 1; }
	@echo "Success, all non-Forgejo tests passed."

$(all_tests): %.test: %.test.sh
	@$(test_limit) $(SHELL) $<

# Prints the root folder of each tracked Cargo project under modules/, one on
# each line. Nested manifests inside another tracked Cargo folder (such as
# workspace members) and symlinks are skipped. Fails outside a Git work tree or
# when no Cargo project is listed.
rust_crates = tracked=$$(git -c core.quotePath=false ls-files -- 'modules/*/Cargo.toml') || exit 1; \
	dirs=$$(printf '%s\n' "$$tracked" | while IFS= read -r f; do \
		[ -n "$$f" ] && [ -f "$$f" ] && [ ! -L "$$f" ] || continue; \
		printf '%s/\n' "$${f%/Cargo.toml}"; \
	done | LC_ALL=C sort -u) || exit 1; \
	[ -n "$$dirs" ] || { echo 'No Rust crates listed' >&2; exit 1; }; \
	prev=''; \
	printf '%s\n' "$$dirs" | while IFS= read -r d; do \
		[ -n "$$d" ] || continue; \
		if [ -n "$$prev" ]; then \
			case $$d in \
			"$$prev"*) continue ;; \
			esac; \
		fi; \
		printf '%s\n' "$${d%/}"; \
		prev=$$d; \
	done

rust-crates:
	@$(rust_crates)

run_rust_crates = crates=$$($(rust_crates)) || exit 1; \
	printf '%s\n' "$$crates" | { \
		status=0; \
		while IFS= read -r dir; do \
			[ -n "$$dir" ] || continue; \
			printf '==> %s: %s\n' "$(1)" "$$dir"; \
			(CDPATH='' cd -- "$$dir" && $(2) </dev/null) || status=1; \
		done; \
		[ "$$status" -eq 0 ] || exit "$$status"; \
	}

lint-rust:
	@$(call run_rust_crates,cargo clippy,cargo clippy --workspace --all-targets --all-features --locked -- -D warnings)
	@echo "Success, all Rust lints passed."

format-check-rust:
	@$(call run_rust_crates,cargo fmt,cargo fmt --all -- --check)
	@echo "Success, all Rust files are formatted."

test-rust:
	@$(call run_rust_crates,cargo test,cargo test --locked --workspace)
	@echo "Success, all Rust tests passed."

clean:
	@echo "Clean"
	rm -f .tarhash
