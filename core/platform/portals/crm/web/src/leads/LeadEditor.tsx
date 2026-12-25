/**
 * The lead form: up to eight sections (Profile, Contacts, Reach
 * and details, Website, Social, Services offered, Photo / tags / dynamic fields, Tracking; the groups of built-in
 * details show for the lead types an admin picked), checked as you type, with a
 * live duplicate check, Cancel / Save & Continue / Save and an error summary after a failed save. The Category is
 * required and picked from the organization's "lead-categories" option list; the services are picked from the
 * Services Offered catalogue titles of the lead's type and category; the photo is cropped to a circle.
 */
import {
  type FileValue, FormAutocomplete, FormCheckbox, FormDate, FormField, FormNumber, FormPhone, FormRows, type FormSection, FormSelect, FormTags, FormText, notifySuccess,
  SectionedForm, StaffPicker, useApi, useDebounced, usePortal, useSchemaForm,
} from '@dashapp/platform-ui';
import Alert from '@mui/material/Alert';
import Autocomplete from '@mui/material/Autocomplete';
import Box from '@mui/material/Box';
import Chip from '@mui/material/Chip';
import Link from '@mui/material/Link';
import Stack from '@mui/material/Stack';
import TextField from '@mui/material/TextField';
import Typography from '@mui/material/Typography';
import { useEffect, useMemo, useState } from 'react';
import { Loading, Problem } from '../common.tsx';
import { CirclePhotoField } from '../shared/CirclePhoto.tsx';
import { stagesFor, type GroupId } from '../api.ts';
import { checkDuplicates, createLead, formPath, metaPath, serviceTitles, updateLead, type Contact, type DuplicateMatch, type FormMeta, type Service, type SocialLink } from './api.ts';
import { DynamicFieldsRenderer } from './DynamicFields.tsx';
import { FindAddress } from './FindAddress.tsx';
import { blankContact, carryOver, errorLabel, formOf, groupOn, leadSchema, newLead, OTHER_SERVICE, toPayload, valuesOf } from './model.ts';

/** The Services Offered catalogue titles for a lead type and category. */
export function useServiceTitles(leadType: string, category: string): { titles: string[]; loading: boolean } {
  const { org } = usePortal();
  const [state, setState] = useState<{ key: string; titles: string[] }>({ key: '', titles: [] });
  const key = `${leadType}|${category.trim()}`;
  useEffect(() => {
    if (!category.trim()) return;
    const ctl = new AbortController();
    serviceTitles(org.slug, leadType, category.trim(), ctl.signal).then((a) => setState({ key, titles: a.titles }), () => setState({ key, titles: [] }));
    return () => ctl.abort();
  }, [org.slug, leadType, category, key]);
  if (!category.trim()) return { titles: [], loading: false };
  return { titles: state.key === key ? state.titles : [], loading: state.key !== key };
}

/** A service's name as a chip shows it: an "Other" row by its custom name. */
export const serviceLabel = (s: Service) => (s.service === OTHER_SERVICE && s.customName.trim() ? s.customName.trim() : s.service);

/** The picked titles as rows, keeping the description of rows already there. */
export function pickServices(current: readonly Service[], picked: readonly string[]): Service[] {
  return picked.map((title) => current.find((s) => serviceLabel(s) === title) ?? { service: title, customName: '', description: '' });
}

/** The services picker: catalogue titles of the lead's type and category (anything else can be typed too). */
export function ServicesPicker({ leadType, category, value, onChange }: Readonly<{ leadType: string; category: string; value: Service[]; onChange: (v: Service[]) => void }>) {
  const { titles, loading } = useServiceTitles(leadType, category);
  const selected = value.map(serviceLabel).filter(Boolean);
  if (!category.trim()) {
    return <TextField size="small" fullWidth disabled label="Services offered" helperText="Pick a category first; the services list loads from it." />;
  }
  return (
    <Autocomplete
      multiple
      freeSolo
      size="small"
      loading={loading}
      options={titles}
      value={selected}
      onChange={(_, picked) => onChange(pickServices(value, picked.map(String)))}
      renderValue={(vals, getItemProps) => vals.map((v, i) => <Chip size="small" label={v} {...getItemProps({ index: i })} key={v} />)}
      renderInput={(p) => (
        <TextField
          {...p}
          label="Services offered"
          name="profile.services"
          placeholder={selected.length ? '' : 'Loaded from your category selection'}
          helperText={titles.length === 0 && !loading ? 'No catalogue services for this category — add them under Data → Services Offered, or type your own.' : 'Auto-loaded from the Services Offered catalogue'}
        />
      )}
    />
  );
}

const isFile = (v: unknown): v is FileValue => typeof v === 'object' && v !== null && typeof (v as FileValue).id === 'string';

const EACH = 'Press Enter after each one';
const grid = { display: 'grid', gridTemplateColumns: { xs: '1fr', md: '1fr 1fr' }, gap: 2 } as const;

type Choices = ReadonlyArray<{ value: string; label: string }>;
const words = (list: readonly string[]): Choices => list.map((value) => ({ value, label: value }));
/** The choices to show: the ones offered, and what the lead already has. */
const withCurrent = (options: Choices, current: readonly string[]): Choices =>
  [...options, ...current.filter((x) => x && !options.some((o) => o.value === x)).map((x) => ({ value: x, label: `${x} (no longer offered)` }))];

/** One service row's title: the catalogue titles, "Other" and the current one. */
function ServiceTitleSelect({ name, leadType, category, value }: Readonly<{ name: string; leadType: string; category: string; value: string | undefined }>) {
  const { titles } = useServiceTitles(leadType, category);
  return <FormSelect name={name} label="Service" options={words([...new Set([...titles, OTHER_SERVICE, ...(value ? [value] : [])])])} />;
}

/** Leads that already hold one of these numbers, emails or the website (500 ms after typing stops). */
export function DuplicateCheck({ contacts, website, exclude, sectionPath }: Readonly<{ contacts: Contact[]; website: string; exclude?: string; sectionPath: string }>) {
  const { org } = usePortal();
  const key = JSON.stringify([contacts.map((c) => [c.phone, c.whatsapp, c.email]), website]);
  const debounced = useDebounced(key, 500);
  const [items, setItems] = useState<DuplicateMatch[]>([]);
  useEffect(() => {
    const [rows, site] = JSON.parse(debounced) as [string[][], string];
    const looked = rows.map(([phone = '', whatsapp = '', email = '']) => ({ ...blankContact(), phone: phone.replace(/\D/g, '').length >= 7 ? phone : '', whatsapp: whatsapp.replace(/\D/g, '').length >= 7 ? whatsapp : '', email }));
    if (!looked.some((c) => c.phone || c.whatsapp || c.email) && !site.trim()) {
      setItems([]);
      return;
    }
    let live = true;
    checkDuplicates(org.slug, looked, site, exclude).then((a) => live && setItems(a.items), () => live && setItems([]));
    return () => {
      live = false;
    };
  }, [debounced, org.slug, exclude]);
  if (items.length === 0) return null;
  return (
    <Alert severity="warning" role="status">
      <Typography variant="subtitle2">Possible duplicates</Typography>
      <Stack component="ul" sx={{ m: 0, pl: 2 }}>
        {items.map((d) => (
          <li key={`${d.id}-${d.value}`}>
            <Link href={`${sectionPath}/${d.id}`}>{d.name}</Link> ({d.typeLabel}) has {d.matched === 'website' ? 'this website' : `this ${d.matched}`}: {d.value}
          </li>
        ))}
      </Stack>
    </Alert>
  );
}

export type LeadEditorProps = Readonly<{
  id?: string;
  /** `/o/acme/leads`: links and where to go after saving. */
  sectionPath: string;
  onCancel: () => void;
  /** After Save: to the lead's page (or back). */
  onSaved: (id: string) => void;
  /** After Save & Continue on a new lead: its address becomes `/:id/edit`. */
  onCreated?: (id: string) => void;
}>;

export function LeadEditor({ id, sectionPath, onCancel, onSaved, onCreated }: LeadEditorProps) {
  const { org } = usePortal();
  const meta = useApi<FormMeta>(id ? formPath(org.slug, id) : metaPath(org.slug));
  if (meta.loading && !meta.data) return <Loading />;
  if (meta.error && !meta.data) return <Problem error={meta.error} retry={meta.reload} />;
  return <EditorForm key={meta.data!.lead?.version ?? 'new'} meta={meta.data!} id={id} sectionPath={sectionPath} onCancel={onCancel} onSaved={onSaved} onCreated={onCreated} />;
}

function EditorForm({ meta, id, sectionPath, onCancel, onSaved, onCreated }: LeadEditorProps & Readonly<{ meta: FormMeta }>) {
  const { org } = usePortal();
  const saved = useMemo(() => (meta.lead ? valuesOf(meta.lead) : null), [meta.lead]);
  const [version, setVersion] = useState(meta.lead?.version);
  const [leadId, setLeadId] = useState(id);
  const schema = useMemo(() => leadSchema(meta.fields, saved?.customValues), [meta.fields, saved]);
  const form = useSchemaForm(schema, {
    defaultValues: formOf(saved ?? newLead(meta)),
    onSubmit: async (values, intent) => {
      const payload = toPayload(values);
      const { lead } = leadId ? await updateLead(org.slug, leadId, payload, version) : await createLead(org.slug, payload);
      notifySuccess(leadId ? 'Lead updated' : 'Lead created');
      setLeadId(lead.id);
      setVersion(lead.version);
      if (intent === 'save') onSaved(lead.id);
      else if (!leadId) onCreated?.(lead.id);
    },
  });
  const { trigger } = form;
  // A saved lead shows at once what is wrong; a new one opens without red.
  useEffect(() => { if (id) void trigger(); }, [id, trigger]);
  const v = form.watch();
  const stages = stagesFor(meta, v.leadType);
  /** Another lead type can have other stages: the lead keeps its stage, or gets the nearest one before it. */
  const setLeadType = (leadType: string) => {
    const next = stagesFor(meta, leadType);
    const base = saved ?? v;
    const keeps = next.some((s) => s.key === v.pipelineStage && s.allowed);
    if (!keeps) form.setValue('pipelineStage', carryOver(stagesFor(meta, base.leadType), next, base.pipelineStage));
  };
  const o = meta.options;
  const ownCategories = (meta.categories ?? []).length === 0;
  const categories = words([...new Set([...(meta.categories ?? []), ...(v.category ? [v.category] : [])])]);
  /** A group shows for its lead types, and while the lead has (or was saved with) something in it. */
  const on = (group: GroupId) => groupOn(meta.groups, group, v) || (saved !== null && groupOn(meta.groups, group, { ...saved, leadType: v.leadType }));
  const areas = meta.areas?.[meta.cities.find((c) => c.toLowerCase() === v.city.trim().toLowerCase()) ?? ''] ?? [];

  const sections: FormSection[] = [
    {
      id: 'profile', title: 'Profile', fields: ['name', 'company', 'leadType', 'category', 'platform', 'profile.handle', 'profile.communityType', 'profile.communityLink', 'city', 'area', 'mapLink'],
      content: (
        <Box sx={grid}>
          <FormText name="name" label="Lead name" required />
          <FormText name="company" label="Company" />
          <FormSelect name="leadType" label="Lead type" options={o.leadTypes} onChange={setLeadType} />
          <FormAutocomplete
            name="category" label="Category" required freeSolo={ownCategories} options={categories}
            hint={categories.length <= 1 ? 'Add your categories under Data › Option lists › Lead categories.' : undefined}
          />
          {on('online') && <FormSelect name="platform" label="Primary platform" none="None" options={o.platforms} />}
          {on('online') && <FormText name="profile.handle" label="Handle" />}
          {on('community') && <FormSelect name="profile.communityType" label="Community type" none="None" options={withCurrent(o.communityTypes, [v.profile.communityType])} />}
          {on('community') && <FormText name="profile.communityLink" label="Community link" />}
          <FormAutocomplete name="city" label="City" freeSolo options={words(meta.cities)} />
          <FormAutocomplete name="area" label="Area" freeSolo options={words(areas)} hint={areas.length ? 'An area from the location list puts the lead on the map more exactly.' : undefined} />
          <FormText name="mapLink" label="Map link" hint="A Google Maps link puts the lead on the map for Nearby." />
          <FindAddress start={[v.area, v.city].map((x) => x.trim()).filter(Boolean).join(', ')} onPick={(link) => form.setValue('mapLink', link, { shouldDirty: true, shouldValidate: true })} />
        </Box>
      ),
    },
    {
      id: 'contacts', title: 'Contacts', fields: ['contacts'],
      content: (
        <FormRows<Contact> name="contacts" label="Contacts" newRow={blankContact} min={1} max={20} addLabel="Add Another Contact" rowTitle={(_, i) => (i === 0 ? 'Primary Contact' : `Contact ${i + 1}`)}>
          {(nameOf) => (
            <Box sx={grid}>
              <FormText name={nameOf('name')} label="Name" />
              <FormText name={nameOf('role')} label="Role" />
              <FormPhone name={nameOf('phone')} label="Mobile" />
              <FormPhone name={nameOf('whatsapp')} label="WhatsApp" />
              <FormText name={nameOf('email')} label="Email" />
            </Box>
          )}
        </FormRows>
      ),
    },
    ...(on('creator') || on('community') ? [{
      id: 'reach', title: 'Reach and details', fields: ['profile.followers', 'profile.engagementRate', 'profile.profileLinks', 'profile.rateCard', 'profile.members'],
      content: (
        <Box sx={grid}>
          {on('creator') && (
            <>
              <FormNumber name="profile.followers" label="Followers" />
              <FormNumber name="profile.engagementRate" label="Engagement rate %" />
              <FormTags name="profile.niches" label="Niches" hint={EACH} />
              <FormTags name="profile.profileLinks" label="Profile links" hint={EACH} />
              <FormSelect
                name="profile.collaborationTypes" label="Collaboration types" options={withCurrent(o.collaborationTypes, v.profile.collaborationTypes)}
                slotProps={{ select: { multiple: true, renderValue: (picked) => (picked as string[]).join(', ') } }}
              />
              <FormText name="profile.rateCard" label="Rate card" multiline minRows={3} />
            </>
          )}
          {on('community') && (
            <>
              <FormNumber name="profile.members" label="Members" />
              <FormSelect name="profile.meetupFrequency" label="Meetup frequency" none="None" options={withCurrent(o.meetupFrequencies, [v.profile.meetupFrequency])} />
              <FormTags name="profile.interests" label="Interests" hint={EACH} />
              <FormTags name="profile.partnershipInterests" label="Partnership interests" hint={EACH} />
            </>
          )}
        </Box>
      ),
    }] : []),
    { id: 'website', title: 'Website', fields: ['website'], content: <FormText name="website" label="Website" hint="https://… or www.…" /> },
    {
      id: 'social', title: 'Social', fields: ['socialProfile', 'profile.socialLinks'],
      content: (
        <Stack spacing={2}>
          <FormText name="socialProfile" label="Instagram link" />
          <FormRows<SocialLink> name="profile.socialLinks" label="Other links" newRow={() => ({ name: '', url: '' })} max={20} addLabel="Add link" rowTitle={(_, i) => `Link ${i + 1}`}>
            {(nameOf) => (
              <Box sx={grid}>
                <FormText name={nameOf('name')} label="Name" />
                <FormText name={nameOf('url')} label="URL" />
              </Box>
            )}
          </FormRows>
        </Stack>
      ),
    },
    ...(on('services') ? [{
      id: 'services', title: 'Services offered', fields: ['profile.services'],
      content: (
        <Stack spacing={2}>
          <ServicesPicker leadType={v.leadType} category={v.category} value={v.profile.services} onChange={(services) => form.setValue('profile.services', services)} />
          <FormRows<Service> name="profile.services" label="Services" newRow={() => ({ service: '', customName: '', description: '' })} addLabel="Add service" rowTitle={(s, i) => s.service || `Service ${i + 1}`}>
            {(nameOf, i) => (
              <Box sx={grid}>
                <ServiceTitleSelect name={nameOf('service')} leadType={v.leadType} category={v.category} value={v.profile.services[i]?.service} />
                {v.profile.services[i]?.service === OTHER_SERVICE && <FormText name={nameOf('customName')} label="Custom service name" />}
                <FormText name={nameOf('description')} label="Description" multiline minRows={2} sx={{ gridColumn: '1 / -1' }} />
              </Box>
            )}
          </FormRows>
        </Stack>
      ),
    }] : []),
    {
      id: 'extras', title: 'Photo, tags and dynamic fields', fields: ['photo', 'tags', 'custom'],
      content: (
        <Stack spacing={2}>
          <FormField<unknown> name="photo">
            {({ value, onChange, error }) => <CirclePhotoField org={org.slug} label="Profile photo" value={isFile(value) ? value : null} onChange={onChange} error={error} />}
          </FormField>
          <FormTags name="tags" label="Tags" hint={EACH} />
          <DynamicFieldsRenderer fields={meta.fields} leadType={v.leadType} />
        </Stack>
      ),
    },
    {
      id: 'tracking', title: 'Tracking', fields: ['leadSource', 'assignee', 'pipelineStage', 'priority', 'nextFollowUp', 'value', 'notes', 'lostReason', 'doNotContact'],
      content: (
        <Box sx={grid}>
          <FormSelect name="leadSource" label="Lead source" none="None" options={o.sources} />
          <FormField<string> name="assignee">
            {({ value, onChange, error, ...input }) => (
              <StaffPicker
                {...input} label="Assigned to" value={value || null} legacy={!value && v.owner ? v.owner : null} error={Boolean(error)} helperText={error}
                onChange={(m) => { onChange(m?.email ?? ''); form.setValue('owner', m?.name ?? ''); }}
              />
            )}
          </FormField>
          <FormSelect name="pipelineStage" label="Status" required options={stages.map((s) => ({ value: s.key, label: s.name, disabled: !s.allowed }))} />
          <FormSelect name="priority" label="Priority" required options={o.priorities} />
          <FormDate name="nextFollowUp" label="Next follow-up" />
          <FormNumber name="value" label="Value" />
          {stages.find((s) => s.key === v.pipelineStage)?.outcome === 'lost' && <FormSelect name="lostReason" label="Lost reason" none="None" options={o.lostReasons} />}
          <FormCheckbox name="doNotContact" label="Do not contact" />
          <FormText name="notes" label="Notes" multiline minRows={3} sx={{ gridColumn: '1 / -1' }} />
        </Box>
      ),
    },
  ];

  return (
    <Stack spacing={2}>
      <DuplicateCheck contacts={v.contacts} website={v.website} exclude={leadId} sectionPath={sectionPath} />
      <SectionedForm form={form} sections={sections} labelOf={errorLabel} onCancel={onCancel} showErrors={Boolean(id)} />
    </Stack>
  );
}
