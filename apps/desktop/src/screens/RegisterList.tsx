import { ChevronRight, FolderPlus, KeyRound, Library } from "lucide-react";
import { TopBar } from "../app/TopBar";
import { href } from "../app/route";
import type { RegisterSummary } from "../engine/types";
import { plural } from "../format";

export function RegisterList({ registers }: { registers: RegisterSummary[] }) {
  if (registers.length === 0) return <Welcome />;
  return (
    <>
      <TopBar title={<h1 className="topbar-title">Your registers</h1>} />
      <main className="page narrow">
        <ul className="register-list">
          {registers.map((register) => (
            <li key={register.id} className="card register-card">
              <span className="register-icon" aria-hidden>
                <Library size={22} />
              </span>
              <div className="register-text">
                <a
                  className="stretched-link register-name"
                  href={href({ screen: "register", registerId: register.id })}
                >
                  {register.name}
                </a>
                <span className="muted">
                  {plural(register.projectCount, "project")}
                  {register.needsAttention > 0 && (
                    <>
                      {" · "}
                      <span className="attention">{register.needsAttention} need a look</span>
                    </>
                  )}
                </span>
                <span className="muted small path">{register.folder}</span>
              </div>
              <ChevronRight aria-hidden size={20} className="muted" />
            </li>
          ))}
        </ul>
        <div className="button-row">
          <a className="button" href={href({ screen: "join" })}>
            <KeyRound aria-hidden size={18} />
            Join with an invite code
          </a>
          <a className="button" href={href({ screen: "create" })}>
            <FolderPlus aria-hidden size={18} />
            Create a register
          </a>
        </div>
      </main>
    </>
  );
}

function Welcome() {
  return (
    <>
      <TopBar />
      <main className="page narrow welcome">
        <img className="welcome-mark" src="/icon.svg" alt="" width={72} height={72} />
        <h1>Share projects with your band</h1>
        <p className="lead">
          Register keeps every version of your projects and shares them with the people you choose.
          You can always go back to an earlier version.
        </p>
        <div className="choice-grid">
          <a className="choice" href={href({ screen: "join" })}>
            <KeyRound aria-hidden size={24} />
            <strong>Join with an invite code</strong>
            <span className="muted">Someone sent you a code to join their register.</span>
          </a>
          <a className="choice" href={href({ screen: "create" })}>
            <FolderPlus aria-hidden size={24} />
            <strong>Create a register</strong>
            <span className="muted">
              Start your own and invite others. You’ll need an online storage account.
            </span>
          </a>
        </div>
      </main>
    </>
  );
}
