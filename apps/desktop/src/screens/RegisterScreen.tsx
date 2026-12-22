import {
  Clock,
  CloudOff,
  FolderPlus,
  Settings as SettingsIcon,
  UserPlus,
  Users,
} from "lucide-react";
import { useState } from "react";
import { TopBar } from "../app/TopBar";
import { href, type Route } from "../app/route";
import {
  isAccessNotActive,
  useAppInfo,
  useLive,
  useUnreachable,
  type Live,
} from "../engine/context";
import type { ProjectList as Projects } from "../engine/projectTypes";
import type { RegisterInfo } from "../engine/registerTypes";
import { summarizeStorage } from "../format";
import { RegisterDialog } from "./RegisterDialog";
import { useRegisterActions, type Actions } from "./useRegisterActions";
import { Notice, Skeleton, StorageText, errorMessage } from "../ui/ui";
import { AddingDetail } from "./AddingDetail";
import { Backups } from "./Backups";
import { NotOwner, People } from "./People";
import { ProjectDetail } from "./projectDetail/ProjectDetail";
import { ProjectList } from "./ProjectList";
import { MemberAccessRefused, isMemberAccessRefused } from "./JoinAgain";
import { OwnerAccessRefused, isOwnerAccessRefused } from "./ReplaceOwnerAccess";
import { Settings } from "./Settings";

type RegisterRoute = Extract<Route, { registerId: string }>;

interface ScreenProps {
  register: RegisterInfo;
  showAllRegisters: boolean;
  route: RegisterRoute;
}

export function RegisterScreen({ register, showAllRegisters, route }: ScreenProps) {
  const projectId = "projectId" in route ? route.projectId : undefined;
  const { actions, added, opened, close } = useRegisterActions(register, projectId);
  const [invited, setInvited] = useState(0);
  const projects = useLive(
    (e) => e.listProjects(register.id),
    `projects:${register.id}`,
    register.id,
  );
  const unreachable = useUnreachable(register.id);

  return (
    <>
      <RegisterHeader
        register={register}
        route={route}
        showAllRegisters={showAllRegisters}
        actions={actions}
      />
      {unreachable && (
        <p className="connection-note" role="status">
          <CloudOff aria-hidden size={16} />
          Register can’t reach the online storage right now. It keeps trying; check the internet
          connection.
        </p>
      )}
      <RegisterPage
        register={register}
        route={route}
        actions={actions}
        projects={projects}
        added={added}
        invited={invited}
      />
      <RegisterDialog
        register={register}
        dialog={opened}
        actions={actions}
        projects={projects.state === "ready" ? projects.data.projects : []}
        close={close}
        onInvited={() => {
          setInvited((n) => n + 1);
        }}
      />
    </>
  );
}

function RegisterHeader({
  register,
  route,
  showAllRegisters,
  actions,
}: ScreenProps & { actions: Actions }) {
  const { trial } = useAppInfo();
  const back =
    route.screen === "register"
      ? showAllRegisters
        ? { href: href({ screen: "registers" }), label: "Registers" }
        : undefined
      : { href: href({ screen: "register", registerId: register.id }), label: "Projects" };
  const titles = {
    register: register.name,
    trash: "Trash",
    backups: "Backups",
    people: "People",
    settings: "Settings",
  };
  const pageLink = (screen: "people" | "settings", label: string, Icon: typeof Users) => (
    <a
      className="button button-quiet"
      href={href({ screen, registerId: register.id })}
      aria-label={label}
    >
      <Icon aria-hidden size={18} />
      <span className="hide-narrow">{label}</span>
    </a>
  );

  return (
    <TopBar
      className={"projectId" in route && route.projectId ? "has-detail" : undefined}
      back={back}
      title={
        <>
          <h1 className="topbar-title">{titles[route.screen]}</h1>
          {route.screen === "register" && (
            <span className="topbar-note muted small hide-narrow">
              <StorageText words={summarizeStorage(register.storage, trial)} />
            </span>
          )}
        </>
      }
      actions={
        route.screen === "register" ? (
          <>
            {register.isOwner && pageLink("people", "People", Users)}
            {pageLink("settings", "Settings", SettingsIcon)}
            <button
              type="button"
              className="button button-primary"
              onClick={() => {
                actions.open({ kind: "add" });
              }}
            >
              <FolderPlus aria-hidden size={18} />
              <span className="hide-narrow">Add project</span>
            </button>
          </>
        ) : (
          route.screen === "people" &&
          register.isOwner && (
            <button
              type="button"
              className="button button-primary"
              onClick={() => {
                actions.open({ kind: "invite" });
              }}
            >
              <UserPlus aria-hidden size={18} />
              <span className="hide-narrow">Invite someone</span>
            </button>
          )
        )
      }
    />
  );
}

function RegisterPage({
  register,
  route,
  actions,
  projects,
  added,
  invited,
}: {
  register: RegisterInfo;
  route: RegisterRoute;
  actions: Actions;
  projects: Live<Projects>;
  added: ReadonlySet<string>;
  invited: number;
}) {
  switch (route.screen) {
    case "backups":
      return <Backups register={register} actions={actions} />;
    case "people":
      return register.isOwner ? <People register={register} reload={invited} /> : <NotOwner />;
    case "settings":
      return <Settings register={register} />;
  }
  if (projects.state === "loading")
    return (
      <main className="page">
        <Skeleton lines={5} />
      </main>
    );
  if (projects.state === "error")
    return (
      <main className="page">
        {isOwnerAccessRefused(register, projects.error) ? (
          <OwnerAccessRefused register={register} />
        ) : isMemberAccessRefused(register, projects.error) ? (
          <MemberAccessRefused register={register} />
        ) : isAccessNotActive(projects.error) ? (
          <Notice tone="info" icon={Clock}>
            {errorMessage(projects.error)}
          </Notice>
        ) : (
          <p role="alert">{errorMessage(projects.error)}</p>
        )}
      </main>
    );
  const inTrash = route.screen === "trash";
  const { projectId } = route;
  const list = { ...projects.data, adding: projects.data.adding.filter((a) => !added.has(a.id)) };
  const adding = inTrash ? undefined : list.adding.find((a) => a.id === projectId);
  return (
    <div className={projectId ? "split has-detail" : "split"}>
      <ProjectList register={register} list={list} selected={projectId} inTrash={inTrash} />
      {adding ? (
        <AddingDetail key={adding.id} register={register} adding={adding} actions={actions} />
      ) : projectId ? (
        <ProjectDetail
          key={projectId}
          register={register}
          projectId={projectId}
          inTrash={inTrash}
          actions={actions}
        />
      ) : (
        <div className="detail-placeholder muted" aria-hidden>
          Choose a project to see its versions.
        </div>
      )}
    </div>
  );
}
