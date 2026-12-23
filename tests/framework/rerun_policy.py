# SPDX-License-Identifier: MIT OR Apache-2.0

"""
rerun_policy.py

Tests for the rerun plugin in `test_framework.rerun`.

Each scenario runs an inner pytest session through `pytester`, with the plugin
loaded by `-p`, the same code tests/conftest.py loads for the real suite.
"""

# pylint: disable=redefined-outer-name

import os
import subprocess

import pytest
from test_framework.rerun import start_attempt

pytest_plugins = ["pytester"]


@pytest.fixture
def inner_session(pytester, monkeypatch):
    """
    A pytester directory that is a git repository, because the framework names
    the log folder after `git describe`, with FLORESTA_TEMP_DIR inside it.
    """
    temp_dir = pytester.path / "floresta-temp"
    temp_dir.mkdir()
    monkeypatch.setenv("FLORESTA_TEMP_DIR", str(temp_dir))

    git = ["git", "-C", str(pytester.path)]
    subprocess.run([*git, "init", "-q"], check=True)
    subprocess.run(
        [*git, "-c", "user.name=t", "-c", "user.email=t@t", "commit"]
        + ["-q", "--allow-empty", "-m", "inner session"],
        check=True,
    )
    return pytester, temp_dir


def run_inner(pytester, source):
    """Run `source` as a test module with the rerun plugin loaded."""
    pytester.makepyfile(test_inner=source)
    return pytester.runpytest_subprocess(
        "-p", "test_framework.rerun", "-p", "no:cacheprovider", "-r", "aR"
    )


def outcomes(result) -> dict:
    """Outcome counts of an inner session, reruns included."""
    return result.parseoutcomes()


def test_first_attempt_touches_nothing(tmp_path):
    """Attempt 1 leaves logs and data of an earlier session alone."""
    logs, data = tmp_path / "logs", tmp_path / "data"
    (logs / "test_x").mkdir(parents=True)
    (data / "test_x").mkdir(parents=True)

    start_attempt("test_x", attempt=1, logs_root=str(logs), data_root=str(data))

    assert sorted(os.listdir(logs)) == ["test_x"]
    assert sorted(os.listdir(data)) == ["test_x"]


def test_rerun_keeps_failed_logs_and_wipes_data(tmp_path):
    """Attempt 3 moves attempt 2's logs aside and deletes its datadir."""
    logs, data = tmp_path / "logs", tmp_path / "data"
    (logs / "test_x").mkdir(parents=True)
    (logs / "test_x" / "florestad0.log").write_text("attempt 2")
    (data / "test_x" / "florestad0").mkdir(parents=True)

    start_attempt("test_x", attempt=3, logs_root=str(logs), data_root=str(data))

    assert sorted(os.listdir(logs)) == ["test_x.attempt-2"]
    assert (logs / "test_x.attempt-2" / "florestad0.log").read_text() == "attempt 2"
    assert not (data / "test_x").exists()


def test_rerun_keeps_logs_of_an_earlier_session(tmp_path):
    """
    Logs of an earlier session on the same commit (`run.sh --preserve-data-dir`)
    are kept, and the failed attempt's logs go to the next free folder.
    """
    logs, data = tmp_path / "logs", tmp_path / "data"
    (logs / "test_x.attempt-1").mkdir(parents=True)
    (logs / "test_x.attempt-1" / "florestad0.log").write_text("earlier session")
    (logs / "test_x").mkdir()
    (logs / "test_x" / "florestad0.log").write_text("attempt 1")

    start_attempt("test_x", attempt=2, logs_root=str(logs), data_root=str(data))

    assert (logs / "test_x.attempt-1" / "florestad0.log").read_text() == (
        "earlier session"
    )
    assert (logs / "test_x.attempt-1.1" / "florestad0.log").read_text() == "attempt 1"
    assert not (logs / "test_x").exists()


def test_rerun_starts_on_clean_datadir(inner_session):
    """
    A test that fails once is rerun on an empty datadir, and the failed
    attempt's log is still there after the rerun.
    """
    pytester, temp_dir = inner_session
    result = run_inner(
        pytester,
        """
        import os
        import pytest
        from test_framework.util import Utility

        @pytest.mark.flaky(reruns=1)
        def test_chain(request):
            name = request.node.name
            data = os.path.join(os.environ["FLORESTA_TEMP_DIR"], "data", name)
            logs = os.path.join(Utility.get_log_path(), name)
            os.makedirs(data, exist_ok=True)
            os.makedirs(logs, exist_ok=True)
            assert os.listdir(data) == []

            open(os.path.join(data, "chain"), "w").close()
            with open(os.path.join(logs, "node.log"), "w") as log:
                log.write(f"attempt {request.node.execution_count}")
            assert request.node.execution_count == 2
        """,
    )

    assert outcomes(result) == {"passed": 1, "rerun": 1}
    (describe,) = os.listdir(temp_dir / "logs")
    kept = temp_dir / "logs" / describe / "test_chain.attempt-1" / "node.log"
    assert kept.read_text() == "attempt 1"


def test_rerun_forgets_reports_of_the_failed_attempt(inner_session):
    """
    pytest-rerunfailures reruns the same item, so the `rep_<phase>` reports
    that conftest.py keeps on it would reach the next attempt's fixtures and
    test until that attempt's own phases replace them.
    """
    pytester, _ = inner_session
    pytester.makeconftest("""
        import pytest

        @pytest.hookimpl(tryfirst=True, hookwrapper=True)
        def pytest_runtest_makereport(item, call):
            rep = (yield).get_result()
            setattr(item, f"rep_{rep.when}", rep)
        """)
    result = run_inner(
        pytester,
        """
        import pytest

        @pytest.fixture
        def reports(request):
            return [p for p in ("setup", "call", "teardown") if hasattr(request.node, f"rep_{p}")]

        @pytest.mark.flaky(reruns=1)
        def test_reports(request, reports):
            assert request.node.execution_count == 2
            assert reports == []
        """,
    )

    assert outcomes(result) == {"passed": 1, "rerun": 1}
