#!/bin/sh
# shellcheck source-path=SCRIPTDIR

# shellcheck source=full-check-helpers.sh
. "$(dirname -- "$0")/full-check-helpers.sh"

recording_check() {
	write_check "$1" <<'EOT'
git diff-files --name-only >"$records/changed-files"
pwd -P >"$records/folder"
printf '%s\n' "$#" >"$records/argument-count"
git rev-parse --show-toplevel >"$records/toplevel"
git ls-files -s >"$records/index"
git status --porcelain --ignored --untracked-files=all | grep -v '^A  ' \
	>"$records/unclean"
find . -path ./.git -prune -o ! -type d -print | LC_ALL=C sort >"$records/files"
env | grep -E '^(GIT_|GITHEAD_|CDPATH=)' >"$records/git-variables"
[ ! -e value ] || cp value "$records/value"
! grep -qs defect value
EOT
}

test_wrong_calls() {
	expect_status 2 'no call: status 2' "$full_check_command"
	expect 'no call: usage printed' output_has 'Usage: aegis-full-check'
	expect_status 2 'unknown call: status 2' "$full_check_command" unstaged
	expect_status 2 'staged with an argument: status 2' \
		"$full_check_command" staged HEAD
	expect_status 2 'commit without a commit: status 2' \
		"$full_check_command" commit
	expect_status 2 'commit with an empty commit: status 2' \
		"$full_check_command" commit ''
	expect_status 2 'commit with two commits: status 2' \
		"$full_check_command" commit HEAD HEAD
	expect_status 2 'queue without a command: status 2' \
		"$full_check_command" queue
	expect_status 0 'help: status 0' "$full_check_command" --help
	expect_status 1 'staged outside a repository: status 1' \
		in_dir "$scratch/home" "$full_check_command" staged
}

test_staged_tree_decides() {
	repository="$scratch/plain repository"
	make_repository "$repository"
	recording_check "$repository"
	printf 'good\n' >"$repository/value"
	git -C "$repository" add -A || exit 1
	expect_status 0 'first commit of a repository passes' \
		git -C "$repository" commit -q -m 'test: first'

	printf 'defect\n' >"$repository/value"
	git -C "$repository" add value || exit 1
	printf 'good\n' >"$repository/value"
	expect_status 1 'staged defect stops the commit despite an unstaged fix' \
		git -C "$repository" commit -q -m 'test: defect'
	expect_text 'check read the staged file' defect "$(record_text value)"

	printf 'fixed\n' >"$repository/value"
	git -C "$repository" add value || exit 1
	printf 'defect\n' >"$repository/value"
	printf 'defect\n' >"$repository/untracked file"
	: >"$repository/intended" || exit 1
	git -C "$repository" add -N intended || exit 1
	clear_records
	expect_status 0 'unstaged defect does not stop the commit' \
		git -C "$repository" commit -q -m 'test: fixed'
	expect_text 'export has only the files of the commit' \
		"$(printf './.githooks/full-check\n./value')" "$(record_text files)"
	expect_text 'check runs without arguments' 0 "$(record_text argument-count)"
	expect_text 'working directory is the root of a repository of its own' \
		"$(record_text folder)" "$(record_text toplevel)"
	expect_text 'index of the export is the tree of the commit' \
		"$(git -C "$repository" ls-tree -r HEAD | sed 's/ blob / /; s/\t/ 0\t/')" \
		"$(record_text index)"
	expect_text 'every file of the export is staged and unchanged' '' \
		"$(record_text unclean)$(record_text changed-files)"
	expect 'export removed' no_export_left
}

test_partial_commits() {
	git -C "$repository" reset -q --hard || exit 1
	printf 'defect\n' >"$repository/value"
	printf 'other\n' >"$repository/other"
	git -C "$repository" add value other || exit 1
	clear_records
	expect_status 0 'commit of one path passes beside a staged defect' \
		git -C "$repository" commit -q -m 'test: other' other
	expect_text 'commit of one path checks the tree of that commit' fixed \
		"$(record_text value)"
	expect_status 1 'commit -a with a defect stops' \
		git -C "$repository" commit -q -a -m 'test: all'
	git -C "$repository" reset -q --hard || exit 1
}

test_inherited_variables() {
	decoy=$scratch/decoy
	make_repository "$decoy"
	printf 'defect\n' >"$decoy/value"
	git -C "$decoy" add value || exit 1
	clear_records
	expect_status 0 'commit with -c options passes' \
		env "CDPATH=$decoy:/" GIT_TRACE2_PARENT_NAME=decoy \
		git -C "$repository" -c core.abbrev=7 commit -q --allow-empty \
		-m 'test: options'
	expect_text 'check sees no Git variable and no CDPATH' '' \
		"$(record_text git-variables)"
	expect_text 'commit without changes checks the whole tree' fixed \
		"$(record_text value)"

	git -C "$repository" worktree add -q "$scratch/linked worktree" -b linked ||
		exit 1
	clear_records
	printf 'linked\n' >"$scratch/linked worktree/value"
	expect_status 0 'commit in a linked worktree passes' \
		git -C "$scratch/linked worktree" commit -q -a -m 'test: linked'
	expect_text 'linked worktree: its own staged file' linked \
		"$(record_text value)"
	expect_text 'linked worktree: no Git variable' '' \
		"$(record_text git-variables)"
	expect_text 'linked worktree: folder of the export' \
		"$(record_text folder)" "$(record_text toplevel)"

	clear_records
	expect_status 0 'variables that select a repository are read first' \
		in_dir "$decoy" env "GIT_DIR=$repository/.git" \
		"GIT_WORK_TREE=$repository" "$full_check_command" staged
	expect_text 'selected repository: its staged file' fixed \
		"$(record_text value)"
	expect_text 'selected repository: no Git variable' '' \
		"$(record_text git-variables)"
}

test_borrowed_objects() {
	borrower="$scratch/borrower of objects"
	git clone -q --shared "$repository" "$borrower" || exit 1
	printf '%s\n' '../../../plain repository/.git/objects' \
		>"$borrower/.git/objects/info/alternates" || exit 1
	git clone -q --shared "$borrower" "$scratch/second borrower" || exit 1
	clear_records
	expect_status 0 'repository with alternates of alternates passes' \
		in_dir "$scratch/second borrower" "$full_check_command" commit HEAD
	expect_text 'repository with alternates: file of the commit' fixed \
		"$(record_text value)"

	: >"$borrower/.git/objects/pack/leftover.tmp" || exit 1
	expect_status 0 'object folder with a stray file passes' \
		in_dir "$borrower" "$full_check_command" commit HEAD
	expect_text 'object folder with a stray file: no warning' '' \
		"$(cat "$command_output")"

	mkdir "$scratch/new objects" || exit 1
	clear_records
	expect_status 0 'object folders of the environment pass' \
		in_dir "$repository" env "GIT_OBJECT_DIRECTORY=$scratch/new objects" \
		"GIT_ALTERNATE_OBJECT_DIRECTORIES=$repository/.git/objects" \
		"$full_check_command" staged
	expect_text 'object folders of the environment: staged file' fixed \
		"$(record_text value)"

	accented="$scratch/$(printf 'caf\303\251')"
	git clone -q --shared "$borrower" "$accented" || exit 1
	expect_status 0 'repository path that is not ASCII passes' \
		in_dir "$accented" "$full_check_command" commit HEAD

	git init -q --object-format=sha256 "$scratch/sha256" || exit 1
	recording_check "$scratch/sha256"
	git -C "$scratch/sha256" add -A || exit 1
	expect_status 0 'SHA-256 repository passes' \
		in_dir "$scratch/sha256" "$full_check_command" staged
}

test_file_kinds() {
	kinds=$scratch/kinds
	make_repository "$kinds"
	recording_check "$kinds"
	accented_name=$(printf 'caf\303\251 file')
	printf 'ignored\n' >"$kinds/.gitignore"
	printf 'tracked\n' >"$kinds/ignored"
	printf 'text\n' >"$kinds/$accented_name"
	printf '#!/bin/sh\n' >"$kinds/program"
	chmod +x "$kinds/program" || exit 1
	ln -s "$accented_name" "$kinds/link" || exit 1
	git -C "$kinds" add -A && git -C "$kinds" add -f ignored || exit 1
	git -C "$kinds" -c advice.addEmbeddedRepo=false \
		update-index --add --cacheinfo \
		"160000,$(git -C "$repository" rev-parse HEAD),submodule" || exit 1
	cat >>"$kinds/.githooks/full-check" <<'EOT' || exit 1
[ "$(cat ignored)" = tracked ] || exit 11
[ -x program ] || exit 12
[ "$(readlink link)" = "$(printf 'caf\303\251 file')" ] || exit 13
[ "$(cat link)" = text ] || exit 14
[ -d submodule ] && [ -z "$(ls -A submodule)" ] || exit 15
EOT
	git -C "$kinds" add -A .githooks || exit 1
	expect_status 0 'ignored, linked, executable and non-ASCII files are exported' \
		in_dir "$kinds" "$full_check_command" staged
	expect_text 'export with these files is unchanged' '' \
		"$(record_text changed-files)$(record_text unclean)"
}

test_commit_call() {
	git -C "$repository" tag -a -m 'test tag' v1.0.0 HEAD || exit 1
	printf 'defect\n' >"$repository/value"
	git -C "$repository" add value || exit 1
	clear_records
	expect_status 0 'commit HEAD ignores the staged defect' \
		in_dir "$repository/.githooks" "$full_check_command" commit HEAD
	expect_text 'commit HEAD: file of the commit' fixed "$(record_text value)"
	expect_status 0 'commit accepts an annotated tag' \
		in_dir "$repository" "$full_check_command" commit v1.0.0
	expect_status 1 'commit refuses an unknown revision' \
		in_dir "$repository" "$full_check_command" commit no-such-revision
	expect 'unknown revision is named' output_has 'no-such-revision'
	expect_status 1 'commit refuses a revision that looks like an option' \
		in_dir "$repository" "$full_check_command" commit --all
	commit_unchecked "$repository" 'test: defect without its check'
	expect_status 1 'commit HEAD finds a committed defect' \
		in_dir "$repository" "$full_check_command" commit HEAD
}

test_exit_status() {
	statuses=$scratch/statuses
	make_repository "$statuses"
	printf 'text\n' >"$statuses/file"
	git -C "$statuses" add -A || exit 1
	expect_status 1 'missing full-check: status 1' \
		in_dir "$statuses" "$full_check_command" staged
	expect 'missing full-check is named' output_has '.githooks/full-check'
	write_check "$statuses" <<'EOT'
printf 'output of the part\n'
exit 23
EOT
	expect_status 1 'full-check that is only in the worktree: status 1' \
		in_dir "$statuses" "$full_check_command" staged
	git -C "$statuses" add -A || exit 1
	expect_status 23 'status of the check is returned' \
		in_dir "$statuses" "$full_check_command" staged
	expect 'output of the check is printed' output_has 'output of the part'
	git -C "$statuses" update-index --chmod=-x .githooks/full-check || exit 1
	expect_status 1 'full-check that is not executable: status 1' \
		in_dir "$statuses" "$full_check_command" staged
	expect 'export removed after a refusal' no_export_left

	lost=$(git -C "$statuses" rev-parse :file) || exit 1
	rm -f -- "$statuses/.git/objects/$(printf '%s' "$lost" | cut -c 1-2)/$(printf '%s' "$lost" | cut -c 3-)"
	git -C "$statuses" update-index --chmod=+x .githooks/full-check || exit 1
	expect_status 1 'missing object: status 1 and no check' \
		in_dir "$statuses" "$full_check_command" staged
	expect 'missing object: check did not run' output_lacks 'output of the part'
	expect 'missing object: export removed' no_export_left
}

test_failed_export() {
	clear_records
	unfiltered=$scratch/unfiltered
	make_repository "$unfiltered"
	write_check "$unfiltered" <<'EOT'
: >"$records/ran"
EOT
	printf 'filtered filter=broken\n' >"$unfiltered/.gitattributes"
	printf 'text\n' >"$unfiltered/filtered"
	git -C "$unfiltered" add -A || exit 1
	git config --global filter.broken.clean cat || exit 1
	git config --global filter.broken.smudge false || exit 1
	git config --global filter.broken.required true || exit 1
	expect_status 1 'file that cannot be exported: status 1' \
		in_dir "$unfiltered" "$full_check_command" staged
	expect 'file that cannot be exported: message' \
		output_has 'cannot export the tree'
	expect 'file that cannot be exported: check did not run' lacks_record ran
	expect 'file that cannot be exported: export removed' no_export_left
	git config --global --remove-section filter.broken || exit 1
}

test_temporary_folder() {
	clear_records
	expect_status 0 'relative TMPDIR is resolved' \
		in_dir "$scratch/linked worktree" env 'TMPDIR=../export parent' \
		"$full_check_command" commit HEAD
	expect_status 1 'missing TMPDIR: status 1' \
		in_dir "$scratch/linked worktree" env "TMPDIR=$scratch/none" \
		"$full_check_command" commit HEAD

	folders=$scratch/folders
	make_repository "$folders"
	write_check "$folders" <<'EOT'
printf '%s\n' "$TMPDIR" >"$records/temporary-folder"
ls -A "$TMPDIR" >"$records/temporary-files" && : >"$TMPDIR/left" || exit 1
git status --short --untracked-files=all >"$records/changed-files"
EOT
	git -C "$folders" add -A || exit 1
	expect_status 0 'check under a relative TMPDIR passes' \
		in_dir "$folders" env 'TMPDIR=../export parent' \
		"$full_check_command" staged
	case $(record_text temporary-folder) in
		"$export_parent"/aegis-full-check.*) below_the_parent=yes ;;
		*) below_the_parent=no ;;
	esac
	expect_text 'check gets an absolute TMPDIR below the one of the caller' \
		yes "$below_the_parent"
	expect_text 'TMPDIR of the check starts empty' '' \
		"$(record_text temporary-files)"
	expect_text 'TMPDIR of the check is outside the exported tree' '' \
		"$(record_text changed-files | grep -v '^A ')"
	expect 'temporary files of the check are removed' no_export_left

	mkdir -p "$scratch/recording" || exit 1
	cat >"$scratch/recording/mktemp" <<EOT || exit 1
#!/bin/sh
printf '%s\n' "\$2" >"\$records/folder-template"
exec $(command -v mktemp) -d "$export_parent/without-tmpdir.XXXXXXXX"
EOT
	chmod +x "$scratch/recording/mktemp" || exit 1
	expect_status 0 'check without a TMPDIR of the caller passes' \
		in_dir "$folders" env -u TMPDIR "PATH=$scratch/recording:$PATH" \
		"$full_check_command" staged
	expect_text 'export without a TMPDIR of the caller is in /var/tmp' \
		/var/tmp/aegis-full-check.XXXXXXXX "$(record_text folder-template)"
	case $(record_text temporary-folder) in
		"$export_parent"/without-tmpdir.*/tmp) inside_the_export=yes ;;
		*) inside_the_export=no ;;
	esac
	expect_text 'check without a TMPDIR of the caller gets one in its export' \
		yes "$inside_the_export"
}

test_template_folder() {
	template=$scratch/template
	mkdir -p "$template" && : >"$template/from-template" || exit 1
	git config --global init.templateDir "$template" || exit 1
	templated=$scratch/templated
	git init -q "$templated" || exit 1
	expect 'template folder reaches a new repository' \
		test -e "$templated/.git/from-template"
	write_check "$templated" <<'EOT'
test ! -e .git/from-template
EOT
	git -C "$templated" add -A || exit 1
	expect_status 0 'template folder does not reach the export' \
		in_dir "$templated" "$full_check_command" staged
	git config --global --unset init.templateDir || exit 1
}

test_wrong_calls
test_staged_tree_decides
test_partial_commits
test_inherited_variables
test_borrowed_objects
test_file_kinds
test_commit_call
test_exit_status
test_failed_export
test_temporary_folder
test_template_folder
finish_tests
